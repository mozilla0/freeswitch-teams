//! Ton-Prüfung für laufende Gespräche.
//!
//! Alle paar Sekunden werden die RTP-Zähler beider Gesprächsseiten bei FreeSWITCH
//! abgefragt (JSON-API `mediaStats`). Kommen auf einer Seite keine Pakete mehr an,
//! während die andere Seite Ton liefert, ist das Gespräch einseitig: Die Gegenseite
//! hört nichts. Das Ergebnis erscheint unter «Gespräche» und im Anrufverlauf.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::config::Config;
use crate::esl;

/// Abfrage-Intervall
const INTERVAL: Duration = Duration::from_secs(4);
/// So lange ohne neue Pakete gilt eine Seite als stumm
const SILENT_AFTER: Duration = Duration::from_secs(8);

/// Zustand einer Gesprächsseite (FreeSWITCH-Kanal)
#[derive(Debug, Clone)]
struct Leg {
    in_packets: u64,
    out_packets: u64,
    mos: f64,
    first_seen: Instant,
    last_change: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// Noch zu früh für eine Aussage
    Unknown,
    Ok,
    Silent,
}

impl Leg {
    fn flow(&self, now: Instant) -> Flow {
        if now.duration_since(self.last_change) < SILENT_AFTER && self.in_packets > 0 {
            Flow::Ok
        } else if now.duration_since(self.first_seen) < SILENT_AFTER {
            Flow::Unknown
        } else {
            Flow::Silent
        }
    }

    fn json(&self, now: Instant) -> Value {
        let state = match self.flow(now) {
            Flow::Unknown => "unknown",
            Flow::Ok => "ok",
            Flow::Silent => "silent",
        };
        json!({
            "state": state,
            "in_packets": self.in_packets,
            "out_packets": self.out_packets,
            "mos": if self.mos > 0.0 { json!((self.mos * 10.0).round() / 10.0) } else { Value::Null },
        })
    }
}

#[derive(Default)]
pub struct MediaMonitor {
    /// Kanal-UUID -> Zähler
    legs: Mutex<HashMap<String, Leg>>,
    /// A-Seiten-UUID -> festgestelltes Problem (für den Anrufverlauf)
    issues: Mutex<HashMap<String, String>>,
}

/// Welche Seite ein Kanal ist (nach dem SIP-Profil im Kanalnamen)
pub fn side_of(channel: &str) -> &'static str {
    if channel.starts_with("sofia/teams/") {
        "teams"
    } else if channel.starts_with("sofia/provider/") {
        "provider"
    } else {
        ""
    }
}

/// Text für ein einseitiges Gespräch: `silent` ist die Seite, von der nichts kommt.
fn issue_text(silent: &str) -> String {
    match silent {
        "teams" => "Kein Ton von Teams".into(),
        "provider" => "Kein Ton vom Provider".into(),
        _ => "Kein Ton".into(),
    }
}

/// Zähler aus der Antwort von `json {"command":"mediaStats",…}`
fn parse_stats(raw: &str) -> Option<(u64, u64, f64)> {
    let v: Value = serde_json::from_str(raw.trim()).ok()?;
    let a = v.get("response")?.get("audio")?;
    let n = |k: &str| a.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    Some((
        n("in_packet_count") as u64,
        n("out_packet_count") as u64,
        n("in_mos"),
    ))
}

fn stats_cmd(uuid: &str) -> String {
    format!(r#"json {{"command":"mediaStats","data":{{"uuid":"{uuid}"}}}}"#)
}

fn is_uuid(u: &str) -> bool {
    !u.is_empty() && u.len() <= 64 && u.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

impl MediaMonitor {
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self::default())
    }

    pub fn spawn(self: &std::sync::Arc<Self>, cfg: Config) {
        let me = std::sync::Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if let Err(e) = me.poll(&cfg).await {
                    tracing::debug!("Ton-Prüfung: {e}");
                }
                tokio::time::sleep(INTERVAL).await;
            }
        });
    }

    async fn poll(&self, cfg: &Config) -> Result<(), esl::EslError> {
        let raw = esl::api(
            &cfg.esl_addr,
            &cfg.esl_password,
            "show detailed_calls as json",
        )
        .await?;
        let parsed: Value = serde_json::from_str(raw.trim()).unwrap_or(json!({}));
        let rows = parsed
            .get("rows")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let s = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();

        // Nur verbundene, nicht gehaltene Gespräche prüfen
        let mut calls = Vec::new();
        let mut uuids = Vec::new();
        for r in &rows {
            let (a, b) = (s(r, "uuid"), s(r, "b_uuid"));
            if s(r, "callstate") != "ACTIVE"
                || !matches!(s(r, "b_callstate").as_str(), "ACTIVE" | "")
                || !is_uuid(&a)
                || !is_uuid(&b)
            {
                continue;
            }
            uuids.push(a.clone());
            uuids.push(b.clone());
            calls.push((
                a,
                s(r, "name"),
                b,
                s(r, "b_name"),
                s(r, "cid_num"),
                s(r, "dest"),
            ));
        }
        let mut legs = self.legs.lock().await;
        if uuids.is_empty() {
            legs.clear();
            return Ok(());
        }
        let cmds: Vec<String> = uuids.iter().map(|u| stats_cmd(u)).collect();
        let refs: Vec<&str> = cmds.iter().map(String::as_str).collect();
        let answers = esl::api_many(&cfg.esl_addr, &cfg.esl_password, &refs).await?;

        let now = Instant::now();
        let live: HashSet<&String> = uuids.iter().collect();
        legs.retain(|k, _| live.contains(k));
        for (uuid, ans) in uuids.iter().zip(answers.iter()) {
            let Some((inp, outp, mos)) = parse_stats(ans) else {
                continue;
            };
            let leg = legs.entry(uuid.clone()).or_insert(Leg {
                in_packets: inp,
                out_packets: outp,
                mos,
                first_seen: now,
                last_change: now,
            });
            if inp != leg.in_packets {
                leg.last_change = now;
            }
            leg.in_packets = inp;
            leg.out_packets = outp;
            leg.mos = mos;
        }

        // Einseitige Gespräche erkennen und einmal pro Gespräch melden
        let mut issues = self.issues.lock().await;
        for (a, a_name, b, b_name, cid, dest) in &calls {
            let (Some(la), Some(lb)) = (legs.get(a), legs.get(b)) else {
                continue;
            };
            let (fa, fb) = (la.flow(now), lb.flow(now));
            let silent = match (fa, fb) {
                (Flow::Silent, Flow::Ok) => side_of(a_name),
                (Flow::Ok, Flow::Silent) => side_of(b_name),
                (Flow::Silent, Flow::Silent) => "beide",
                _ => continue,
            };
            let text = if silent == "beide" {
                "Kein Ton in beide Richtungen".to_string()
            } else {
                issue_text(silent)
            };
            if issues.get(a) != Some(&text) {
                tracing::warn!(
                    "{text}: Gespräch {cid} -> {dest}. Firewall für RTP (UDP) prüfen, siehe README «Kein Ton»"
                );
                issues.insert(a.clone(), text);
            }
        }
        // Speicher begrenzen (Einträge ohne Auflegen-Ereignis)
        if issues.len() > 500 {
            issues.clear();
        }
        Ok(())
    }

    /// Ton-Zustand pro Seite eines Gesprächs für die Anzeige
    pub async fn call_media(&self, a: &str, a_name: &str, b: &str, b_name: &str) -> Value {
        let legs = self.legs.lock().await;
        let now = Instant::now();
        let mut out = serde_json::Map::new();
        for (uuid, name) in [(a, a_name), (b, b_name)] {
            let side = side_of(name);
            if side.is_empty() {
                continue;
            }
            if let Some(l) = legs.get(uuid) {
                out.insert(side.into(), l.json(now));
            }
        }
        Value::Object(out)
    }

    /// Festgestelltes Problem eines beendeten Gesprächs abholen (und vergessen)
    pub async fn take_issue(&self, a_uuid: &str) -> String {
        self.issues.lock().await.remove(a_uuid).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_media_stats() {
        let raw = r#"{"command":"mediaStats","data":{"uuid":"x"},"status":"success","response":{"audio":{"in_packet_count":1500,"out_packet_count":1490,"in_mos":4.43}}}"#;
        assert_eq!(parse_stats(raw), Some((1500, 1490, 4.43)));
        assert_eq!(parse_stats(r#"{"response":{}}"#), None);
    }

    #[test]
    fn flow_states() {
        let t0 = Instant::now();
        let mut l = Leg {
            in_packets: 0,
            out_packets: 0,
            mos: 0.0,
            first_seen: t0,
            last_change: t0,
        };
        assert_eq!(l.flow(t0 + Duration::from_secs(2)), Flow::Unknown);
        assert_eq!(l.flow(t0 + Duration::from_secs(10)), Flow::Silent);
        l.in_packets = 400;
        l.last_change = t0 + Duration::from_secs(9);
        assert_eq!(l.flow(t0 + Duration::from_secs(10)), Flow::Ok);
        assert_eq!(l.flow(t0 + Duration::from_secs(20)), Flow::Silent);
    }

    #[test]
    fn sides() {
        assert_eq!(
            side_of("sofia/teams/+41441234567@sip.pstnhub.microsoft.com"),
            "teams"
        );
        assert_eq!(side_of("sofia/provider/0791234567@192.0.2.1"), "provider");
        assert_eq!(side_of("loopback/x"), "");
        assert!(is_uuid("16ace0a6-de8a-411a-87e7-2f7c3ea5c522"));
        assert!(!is_uuid("x\"}"));
    }
}
