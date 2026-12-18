//! Anmeldung: Argon2-Passwort, signiertes Sitzungs-Cookie (HMAC-SHA256).

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

pub const COOKIE_NAME: &str = "sbcgui";

type HmacSha256 = Hmac<Sha256>;

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok(),
        Err(_) => false,
    }
}

pub fn constant_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

fn sign(secret: &[u8], payload: &str) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC akzeptiert jede Schlüssellänge");
    mac.update(payload.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// Token: base64(user|ablauf).base64(hmac)
pub fn make_token(secret: &[u8], user: &str, hours: i64) -> String {
    let expires = chrono::Utc::now().timestamp() + hours * 3600;
    let payload = format!("{user}|{expires}");
    format!("{}.{}", B64.encode(&payload), B64.encode(sign(secret, &payload)))
}

pub fn verify_token(secret: &[u8], token: &str) -> Option<String> {
    let (p, s) = token.split_once('.')?;
    let payload = String::from_utf8(B64.decode(p).ok()?).ok()?;
    let sig = B64.decode(s).ok()?;
    let expected = sign(secret, &payload);
    if !bool::from(sig.ct_eq(&expected)) {
        return None;
    }
    let (user, expires) = payload.rsplit_once('|')?;
    if expires.parse::<i64>().ok()? < chrono::Utc::now().timestamp() {
        return None;
    }
    Some(user.to_string())
}

pub fn cookie_value(header: &str, name: &str) -> Option<String> {
    header.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        (k == name).then(|| v.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_roundtrip() {
        let secret = b"0123456789abcdef0123456789abcdef";
        let t = make_token(secret, "admin", 1);
        assert_eq!(verify_token(secret, &t).as_deref(), Some("admin"));
        assert!(verify_token(b"anderes-geheimnis-anderes-geheim", &t).is_none());
        let mut broken = t.clone();
        broken.push('x');
        assert!(verify_token(secret, &broken).is_none());
    }

    #[test]
    fn expired_token() {
        let secret = b"0123456789abcdef0123456789abcdef";
        let t = make_token(secret, "admin", -1);
        assert!(verify_token(secret, &t).is_none());
    }

    #[test]
    fn password() {
        let h = hash_password("geheim").unwrap();
        assert!(verify_password(&h, "geheim"));
        assert!(!verify_password(&h, "falsch"));
    }

    #[test]
    fn cookies() {
        assert_eq!(cookie_value("a=1; sbcgui=xyz; b=2", "sbcgui").as_deref(), Some("xyz"));
        assert_eq!(cookie_value("a=1", "sbcgui"), None);
    }
}
