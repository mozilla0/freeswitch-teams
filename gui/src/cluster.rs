//! Hochverfügbarkeit mit zwei SBCs: Primär- und Sekundärknoten.
//!
//! Der Primärknoten verwaltet beide: Er zeigt den Status des Sekundärknotens,
//! überträgt Einstellungen und startet die Knoten beim Übernehmen nacheinander neu.
//! Die Knoten sprechen über eine eigene Schnittstelle (CLUSTER_BIND), jede Nachricht ist
//! mit AES-256-GCM verschlüsselt und authentisiert (Schlüssel aus CLUSTER_KEY), mit
//! Zeitstempel und Einmalwert gegen Wiederholung. Auch über ein unverschlüsseltes Netz
//! bleibt der Inhalt (z. B. das Provider-Passwort) damit geschützt.

use std::{collections::HashMap, time::Duration};

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use tokio::sync::Mutex;

/// Erlaubte Zeitabweichung zwischen den Knoten (Sekunden)
const MAX_SKEW: i64 = 60;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NodeRole {
    Primary,
    Secondary,
}

impl NodeRole {
    pub fn as_str(self) -> &'static str {
        match self {
            NodeRole::Primary => "primary",
            NodeRole::Secondary => "secondary",
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Envelope {
    ts: i64,
    nonce: String,
    ct: String,
}

pub struct Cluster {
    pub role: NodeRole,
    pub name: String,
    pub peer_url: Option<String>,
    /// Einstellungen, die nicht übertragen werden (pro Knoten verschieden)
    pub no_sync: Vec<String>,
    key: [u8; 32],
    http: reqwest::Client,
    seen: Mutex<HashMap<[u8; 12], i64>>,
}

impl Cluster {
    pub fn new(
        role: NodeRole,
        name: String,
        peer_url: Option<String>,
        secret: &str,
        no_sync: Vec<String>,
    ) -> Self {
        Self {
            role,
            name,
            peer_url,
            no_sync,
            key: derive_key(secret),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(4))
                .build()
                .expect("HTTP-Client"),
            seen: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_primary(&self) -> bool {
        self.role == NodeRole::Primary
    }

    /// Nachricht verschlüsseln. `aad` bindet sie an Richtung und Vorgang.
    pub fn seal(&self, aad: &str, value: &Value) -> Envelope {
        let ts = chrono::Utc::now().timestamp();
        let mut nonce = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce);
        let cipher = Aes256Gcm::new_from_slice(&self.key).expect("Schlüssellänge");
        let plaintext = serde_json::to_vec(value).unwrap_or_default();
        let aad = format!("{aad}|{ts}");
        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &plaintext,
                    aad: aad.as_bytes(),
                },
            )
            .expect("Verschlüsselung");
        Envelope {
            ts,
            nonce: B64.encode(nonce),
            ct: B64.encode(ct),
        }
    }

    /// Nachricht prüfen und entschlüsseln (Zeitfenster, Einmalwert, Authentizität).
    pub async fn open(&self, aad: &str, env: &Envelope) -> Result<Value, String> {
        let now = chrono::Utc::now().timestamp();
        if (now - env.ts).abs() > MAX_SKEW {
            return Err(
                "Zeitstempel ausserhalb des erlaubten Fensters (Uhrzeit der Knoten prüfen)".into(),
            );
        }
        let nonce: [u8; 12] = B64
            .decode(&env.nonce)
            .ok()
            .and_then(|n| n.try_into().ok())
            .ok_or("Ungültiger Einmalwert")?;
        let ct = B64.decode(&env.ct).map_err(|_| "Ungültige Nachricht")?;
        let cipher = Aes256Gcm::new_from_slice(&self.key).expect("Schlüssellänge");
        let aad = format!("{aad}|{}", env.ts);
        let plain = cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &ct,
                    aad: aad.as_bytes(),
                },
            )
            .map_err(|_| "Nachricht nicht authentisch (CLUSTER_KEY prüfen)".to_string())?;
        {
            let mut seen = self.seen.lock().await;
            seen.retain(|_, ts| now - *ts <= 2 * MAX_SKEW);
            if seen.insert(nonce, env.ts).is_some() {
                return Err("Nachricht wurde bereits verarbeitet".into());
            }
        }
        serde_json::from_slice(&plain).map_err(|e| format!("Ungültiger Inhalt: {e}"))
    }

    /// Vorgang beim anderen Knoten aufrufen.
    pub async fn call(&self, op: &str, body: &Value) -> Result<Value, String> {
        let base = self
            .peer_url
            .as_deref()
            .ok_or("CLUSTER_PEER_URL ist nicht gesetzt")?;
        let url = format!("{}/cluster/{op}", base.trim_end_matches('/'));
        let env = self.seal(&format!("req|{op}"), body);
        let res = self
            .http
            .post(&url)
            .json(&env)
            .send()
            .await
            .map_err(|e| format!("Knoten nicht erreichbar: {e}"))?;
        let status = res.status();
        let reply: Envelope = res
            .json()
            .await
            .map_err(|_| format!("Unerwartete Antwort des Knotens (HTTP {status})"))?;
        let value = self.open(&format!("res|{op}"), &reply).await?;
        if let Some(err) = value.get("error").and_then(Value::as_str) {
            return Err(err.to_string());
        }
        Ok(value)
    }
}

fn derive_key(secret: &str) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(secret.as_bytes()).expect("HMAC");
    mac.update(b"freeswitch-teams cluster v1");
    mac.finalize().into_bytes().into()
}

/// Prüfsumme der übertragbaren Einstellungen, um Abweichungen zu erkennen.
pub fn settings_hash(
    overrides: &std::collections::BTreeMap<String, String>,
    no_sync: &[String],
) -> String {
    use sha2::Digest;
    let mut h = Sha256::new();
    for (k, v) in overrides {
        if no_sync.iter().any(|n| n == k) {
            continue;
        }
        h.update(k.as_bytes());
        h.update([0]);
        h.update(v.as_bytes());
        h.update([0]);
    }
    hex(&h.finalize()[..8])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(secret: &str) -> Cluster {
        Cluster::new(NodeRole::Primary, "a".into(), None, secret, vec![])
    }

    #[tokio::test]
    async fn roundtrip_and_replay() {
        let a = node("0123456789abcdef0123456789abcdef");
        let b = node("0123456789abcdef0123456789abcdef");
        let env = a.seal("req|status", &json!({ "x": 1 }));
        assert_eq!(b.open("req|status", &env).await.unwrap()["x"], 1);
        // gleiche Nachricht ein zweites Mal: abgelehnt
        assert!(b.open("req|status", &env).await.is_err());
    }

    #[tokio::test]
    async fn rejects_wrong_key_and_context() {
        let a = node("0123456789abcdef0123456789abcdef");
        let b = node("ffffffffffffffffffffffffffffffff");
        let env = a.seal("req|status", &json!({}));
        assert!(b.open("req|status", &env).await.is_err());
        let c = node("0123456789abcdef0123456789abcdef");
        let env = a.seal("req|status", &json!({}));
        // an einen anderen Vorgang gebunden
        assert!(c.open("req|apply", &env).await.is_err());
    }

    #[tokio::test]
    async fn rejects_old_messages() {
        let a = node("0123456789abcdef0123456789abcdef");
        let mut env = a.seal("req|status", &json!({}));
        env.ts -= 600;
        assert!(a.open("req|status", &env).await.is_err());
    }

    #[test]
    fn hash_ignores_local_keys() {
        let mut m = std::collections::BTreeMap::new();
        m.insert("PROVIDER_PROXY".to_string(), "sip.example.net".to_string());
        let h1 = settings_hash(&m, &["PROVIDER_PASSWORD".into()]);
        m.insert("PROVIDER_PASSWORD".to_string(), "geheim".to_string());
        assert_eq!(h1, settings_hash(&m, &["PROVIDER_PASSWORD".into()]));
        m.insert("MAX_SESSIONS".to_string(), "60".to_string());
        assert_ne!(h1, settings_hash(&m, &["PROVIDER_PASSWORD".into()]));
    }
}
