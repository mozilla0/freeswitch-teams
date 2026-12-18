//! Signierte Cookies (HMAC-SHA256) für Sitzung und Login-Ablauf.
//! Sitzung: höchstens 8 h, endet nach 60 min Inaktivität; Änderungen nur mit Anmeldung jünger als 30 min.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

fn sign(secret: &[u8], payload: &str) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC akzeptiert jede Schlüssellänge");
    mac.update(payload.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// Token: base64(inhalt|ablauf).base64(hmac)
pub fn make_token(secret: &[u8], content: &str, ttl_secs: i64) -> String {
    let expires = chrono::Utc::now().timestamp() + ttl_secs;
    let payload = format!("{content}|{expires}");
    format!(
        "{}.{}",
        B64.encode(&payload),
        B64.encode(sign(secret, &payload))
    )
}

/// Prüft Signatur und Ablauf und liefert den Inhalt.
pub fn verify_token(secret: &[u8], token: &str) -> Option<String> {
    let (p, s) = token.split_once('.')?;
    let payload = String::from_utf8(B64.decode(p).ok()?).ok()?;
    let sig = B64.decode(s).ok()?;
    let expected = sign(secret, &payload);
    if !bool::from(sig.ct_eq(&expected)) {
        return None;
    }
    let (content, expires) = payload.rsplit_once('|')?;
    if expires.parse::<i64>().ok()? < chrono::Utc::now().timestamp() {
        return None;
    }
    Some(content.to_string())
}

pub fn constant_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

pub fn cookie_value(header: &str, name: &str) -> Option<String> {
    header.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        (k == name).then(|| v.to_string())
    })
}

/// Höchstdauer einer Sitzung
pub const SESSION_MAX_SECS: i64 = 8 * 3600;
/// Sitzung endet nach dieser Inaktivität
pub const SESSION_IDLE_SECS: i64 = 60 * 60;
/// Änderungen nur, wenn die Anmeldung höchstens so alt ist
pub const FRESH_LOGIN_SECS: i64 = 30 * 60;

/// Cookie-Name; mit HTTPS als __Host-Cookie (nur Secure, Path=/, ohne Domain)
pub fn session_cookie_name(secure: bool) -> &'static str {
    if secure {
        "__Host-sbcgui"
    } else {
        "sbcgui"
    }
}

pub fn flow_cookie_name(secure: bool) -> &'static str {
    if secure {
        "__Host-sbcgui_login"
    } else {
        "sbcgui_login"
    }
}

/// Angemeldeter Benutzer, im Sitzungs-Cookie tabulatorgetrennt gespeichert.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionUser {
    pub upn: String,
    pub name: String,
    pub role: crate::oidc::Role,
    /// Zeitpunkt der Anmeldung (Unix-Sekunden)
    pub login_at: i64,
    /// Letzte Aktivität (Unix-Sekunden)
    pub seen_at: i64,
}

impl SessionUser {
    pub fn encode(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '|'], " ");
        format!(
            "{}\t{}\t{}\t{}\t{}",
            clean(&self.upn),
            clean(&self.name),
            self.role.as_str(),
            self.login_at,
            self.seen_at
        )
    }

    pub fn decode(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split('\t').collect();
        let [upn, name, role, login_at, seen_at] = parts.as_slice() else {
            return None;
        };
        Some(Self {
            upn: upn.to_string(),
            name: name.to_string(),
            role: crate::oidc::Role::parse(role)?,
            login_at: login_at.parse().ok()?,
            seen_at: seen_at.parse().ok()?,
        })
    }

    /// Restlaufzeit der Sitzung in Sekunden (≤ 0 = abgelaufen)
    pub fn remaining(&self, now: i64) -> i64 {
        (self.login_at + SESSION_MAX_SECS).min(self.seen_at + SESSION_IDLE_SECS) - now
    }

    pub fn is_fresh(&self, now: i64) -> bool {
        now - self.login_at <= FRESH_LOGIN_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"0123456789abcdef0123456789abcdef";

    #[test]
    fn token_roundtrip() {
        let t = make_token(SECRET, "anna@example.ch\tAnna", 60);
        assert_eq!(
            verify_token(SECRET, &t).as_deref(),
            Some("anna@example.ch\tAnna")
        );
        assert!(verify_token(b"anderes-geheimnis-anderes-geheim", &t).is_none());
        let mut broken = t.clone();
        broken.push('x');
        assert!(verify_token(SECRET, &broken).is_none());
    }

    #[test]
    fn content_with_separator() {
        let t = make_token(SECRET, "a|b|c", 60);
        assert_eq!(verify_token(SECRET, &t).as_deref(), Some("a|b|c"));
    }

    #[test]
    fn expired_token() {
        let t = make_token(SECRET, "x", -1);
        assert!(verify_token(SECRET, &t).is_none());
    }

    #[test]
    fn session_user() {
        let u = SessionUser {
            upn: "anna@example.ch".into(),
            name: "Anna Muster".into(),
            role: crate::oidc::Role::Admin,
            login_at: 1000,
            seen_at: 2000,
        };
        assert_eq!(SessionUser::decode(&u.encode()), Some(u.clone()));
        // Leerlauf: 60 min nach letzter Aktivität
        assert_eq!(u.remaining(2000), SESSION_IDLE_SECS);
        // Höchstdauer: 8 h nach Anmeldung, auch bei Aktivität
        let busy = SessionUser {
            seen_at: 1000 + SESSION_MAX_SECS - 10,
            ..u.clone()
        };
        assert_eq!(busy.remaining(1000 + SESSION_MAX_SECS - 10), 10);
        assert!(u.is_fresh(1000 + FRESH_LOGIN_SECS));
        assert!(!u.is_fresh(1001 + FRESH_LOGIN_SECS));
    }

    #[test]
    fn cookies() {
        assert_eq!(
            cookie_value("a=1; sbcgui=xyz; b=2", "sbcgui").as_deref(),
            Some("xyz")
        );
        assert_eq!(cookie_value("a=1", "sbcgui"), None);
    }
}
