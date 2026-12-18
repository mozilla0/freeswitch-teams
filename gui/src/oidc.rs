//! Anmeldung über Microsoft Entra ID (OpenID Connect, Authorization Code mit PKCE).
//!
//! - Die App authentisiert sich nur mit Zertifikat (private_key_jwt, RFC 7523). Kein Client Secret.
//! - Angefordert wird neben dem ID-Token ein Zugriffstoken für den eigenen API-Scope
//!   `api://<client-id>/access`. Darin stehen `amr` (MFA-Nachweis) und `roles` (App-Rollen).
//! - Geprüft werden Signatur (JWKS), Aussteller, Zielgruppe, Ablauf, Nonce, Tenant, MFA und Rolle.

use std::time::Duration;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::RngCore;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};

/// amr-Werte, die als Mehrfaktor-Anmeldung gelten
/// (mfa = MFA, ngcmfa = Windows Hello for Business, fido = FIDO2-Schlüssel/Passkey)
const MFA_METHODS: &[&str] = &["mfa", "ngcmfa", "fido"];

pub const ROLE_ADMIN: &str = "SBC.Admin";
pub const ROLE_READER: &str = "SBC.Reader";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Admin,
    Reader,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::Reader => "reader",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "admin" => Some(Role::Admin),
            "reader" => Some(Role::Reader),
            _ => None,
        }
    }
}

/// Angaben zum Zertifikat der App (für Status und Ablaufwarnung)
#[derive(Clone, Debug, Serialize)]
pub struct CertInfo {
    pub subject: String,
    pub not_after: i64,
    pub sha1: String,
}

impl CertInfo {
    pub fn days_left(&self) -> i64 {
        (self.not_after - chrono::Utc::now().timestamp()).div_euclid(86400)
    }
}

pub struct Entra {
    pub tenant_id: String,
    pub client_id: String,
    pub public_url: String,
    pub redirect_uri: String,
    pub cert: CertInfo,
    key: EncodingKey,
    x5t: String,
    x5t_s256: String,
    http: reqwest::Client,
}

#[derive(Debug)]
pub struct LoggedIn {
    pub upn: String,
    pub name: String,
    pub oid: String,
    pub role: Role,
    pub amr: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct IdClaims {
    pub tid: String,
    pub oid: String,
    pub nonce: String,
    pub preferred_username: Option<String>,
    pub email: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct AccessClaims {
    pub tid: String,
    pub oid: String,
    pub scp: String,
    pub amr: Vec<String>,
    pub roles: Vec<String>,
    pub upn: Option<String>,
    pub unique_name: Option<String>,
}

fn is_guid(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// DER-Bytes des ersten PEM-Blocks mit dem angegebenen Typ.
fn pem_block(pem: &str, label: &str) -> Option<Vec<u8>> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem.find(&begin)? + begin.len();
    let stop = start + pem[start..].find(&end)?;
    let b64: String = pem[start..stop]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

/// Privaten Schlüssel (PKCS#8 oder PKCS#1) aus einer PEM-Datei mit Zertifikat und Schlüssel lesen.
fn private_key_pem(pem: &str) -> Option<String> {
    for label in ["PRIVATE KEY", "RSA PRIVATE KEY"] {
        let begin = format!("-----BEGIN {label}-----");
        let end = format!("-----END {label}-----");
        if let (Some(s), Some(e)) = (pem.find(&begin), pem.find(&end)) {
            return Some(pem[s..e + end.len()].to_string());
        }
    }
    None
}

pub fn random_urlsafe(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    B64URL.encode(buf)
}

pub fn pkce_challenge(verifier: &str) -> String {
    B64URL.encode(Sha256::digest(verifier.as_bytes()))
}

#[derive(Serialize)]
struct AssertionClaims<'a> {
    aud: &'a str,
    iss: &'a str,
    sub: &'a str,
    jti: String,
    iat: i64,
    nbf: i64,
    exp: i64,
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
    access_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct Jwks {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct Jwk {
    kid: Option<String>,
    kty: String,
    n: Option<String>,
    e: Option<String>,
}

impl Entra {
    /// `pem` enthält Zertifikat und privaten Schlüssel (RSA).
    pub fn new(
        tenant_id: String,
        client_id: String,
        public_url: String,
        pem: &str,
    ) -> Result<Self, String> {
        if !is_guid(&tenant_id) {
            return Err("ENTRA_TENANT_ID muss die Tenant-ID (GUID) sein".into());
        }
        if !is_guid(&client_id) {
            return Err("ENTRA_CLIENT_ID muss die Anwendungs-ID (GUID) sein".into());
        }
        let public_url = public_url.trim_end_matches('/').to_string();
        let local = public_url.starts_with("http://localhost")
            || public_url.starts_with("http://127.0.0.1");
        if !public_url.starts_with("https://") && !local {
            return Err(
                "GUI_PUBLIC_URL muss mit https:// beginnen (http nur für localhost)".into(),
            );
        }
        let der =
            pem_block(pem, "CERTIFICATE").ok_or("Kein Zertifikat in der PEM-Datei gefunden")?;
        let key_pem =
            private_key_pem(pem).ok_or("Kein privater Schlüssel in der PEM-Datei gefunden")?;
        let key = EncodingKey::from_rsa_pem(key_pem.as_bytes())
            .map_err(|e| format!("Privater Schlüssel nicht lesbar (RSA erwartet): {e}"))?;
        let (_, x509) = x509_parser::parse_x509_certificate(&der)
            .map_err(|e| format!("Zertifikat ungültig: {e}"))?;
        let sha1_hex: String = Sha1::digest(&der)
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        let cert = CertInfo {
            subject: x509.subject().to_string(),
            not_after: x509.validity().not_after.timestamp(),
            sha1: sha1_hex,
        };
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            redirect_uri: format!("{public_url}/auth/callback"),
            public_url,
            tenant_id,
            client_id,
            cert,
            x5t: B64URL.encode(Sha1::digest(&der)),
            x5t_s256: B64URL.encode(Sha256::digest(&der)),
            key,
            http,
        })
    }

    fn authority(&self) -> String {
        format!("https://login.microsoftonline.com/{}", self.tenant_id)
    }

    fn token_url(&self) -> String {
        format!("{}/oauth2/v2.0/token", self.authority())
    }

    fn scope(&self) -> String {
        format!("openid profile api://{}/access", self.client_id)
    }

    pub fn authorize_url(
        &self,
        state: &str,
        nonce: &str,
        verifier: &str,
        force_login: bool,
    ) -> String {
        let challenge = pkce_challenge(verifier);
        let scope = self.scope();
        let mut params = vec![
            ("client_id", self.client_id.as_str()),
            ("response_type", "code"),
            ("response_mode", "query"),
            ("redirect_uri", self.redirect_uri.as_str()),
            ("scope", scope.as_str()),
            ("state", state),
            ("nonce", nonce),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
        ];
        // Für Änderungen ist eine frische Anmeldung nötig
        params.push((
            "prompt",
            if force_login {
                "login"
            } else {
                "select_account"
            },
        ));
        reqwest::Url::parse_with_params(
            &format!("{}/oauth2/v2.0/authorize", self.authority()),
            &params,
        )
        .expect("gültige URL")
        .to_string()
    }

    pub fn logout_url(&self) -> String {
        reqwest::Url::parse_with_params(
            &format!("{}/oauth2/v2.0/logout", self.authority()),
            &[(
                "post_logout_redirect_uri",
                format!("{}/login", self.public_url),
            )],
        )
        .expect("gültige URL")
        .to_string()
    }

    /// Client Assertion: mit dem privaten Schlüssel signiertes JWT, x5t = Fingerabdruck des Zertifikats.
    pub fn client_assertion(&self) -> Result<String, String> {
        let mut header = Header::new(Algorithm::RS256);
        header.typ = Some("JWT".into());
        header.x5t = Some(self.x5t.clone());
        header.x5t_s256 = Some(self.x5t_s256.clone());
        let now = chrono::Utc::now().timestamp();
        let aud = self.token_url();
        let claims = AssertionClaims {
            aud: &aud,
            iss: &self.client_id,
            sub: &self.client_id,
            jti: random_urlsafe(16),
            iat: now,
            nbf: now - 30,
            exp: now + 300,
        };
        jsonwebtoken::encode(&header, &claims, &self.key).map_err(|e| e.to_string())
    }

    /// App-Token für Microsoft Graph (Client Credentials mit Zertifikat).
    /// Liefert Token und Ablauf (Unix-Sekunden).
    pub async fn app_token(&self) -> Result<(String, i64), String> {
        let assertion = self.client_assertion()?;
        let res = self
            .http
            .post(self.token_url())
            .form(&[
                ("grant_type", "client_credentials"),
                ("client_id", self.client_id.as_str()),
                ("scope", "https://graph.microsoft.com/.default"),
                (
                    "client_assertion_type",
                    "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
                ),
                ("client_assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("Entra ID nicht erreichbar: {e}"))?;
        let body: TokenResponse = res
            .json()
            .await
            .map_err(|e| format!("Ungültige Antwort von Entra ID: {e}"))?;
        if let Some(err) = body.error {
            let desc = body.error_description.unwrap_or_default();
            return Err(format!(
                "Entra ID: {err} {}",
                desc.lines().next().unwrap_or("")
            ));
        }
        let token = body
            .access_token
            .ok_or("Entra ID hat kein Token geliefert")?;
        let exp = chrono::Utc::now().timestamp() + body.expires_in.unwrap_or(3600);
        Ok((token, exp))
    }

    /// Tauscht den Code gegen Tokens und prüft sie vollständig.
    pub async fn complete(
        &self,
        code: &str,
        verifier: &str,
        nonce: &str,
    ) -> Result<LoggedIn, String> {
        let assertion = self.client_assertion()?;
        let scope = self.scope();
        let res = self
            .http
            .post(self.token_url())
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", self.client_id.as_str()),
                ("code", code),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("code_verifier", verifier),
                ("scope", scope.as_str()),
                (
                    "client_assertion_type",
                    "urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
                ),
                ("client_assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(|e| format!("Entra ID nicht erreichbar: {e}"))?;
        let body: TokenResponse = res
            .json()
            .await
            .map_err(|e| format!("Ungültige Antwort von Entra ID: {e}"))?;
        if let Some(err) = body.error {
            let desc = body.error_description.unwrap_or_default();
            return Err(format!(
                "Entra ID: {err} {}",
                desc.lines().next().unwrap_or("")
            ));
        }
        let id_token = body
            .id_token
            .ok_or("Entra ID hat kein ID-Token geliefert")?;
        let access_token = body
            .access_token
            .ok_or("Entra ID hat kein Zugriffstoken geliefert")?;

        let jwks = self.fetch_jwks().await?;
        let id: IdClaims = self.verify(
            &id_token,
            &jwks,
            std::slice::from_ref(&self.client_id),
            &[format!("{}/v2.0", self.authority())],
        )?;
        let access: AccessClaims = self.verify(
            &access_token,
            &jwks,
            &[self.client_id.clone(), format!("api://{}", self.client_id)],
            &[
                format!("{}/v2.0", self.authority()),
                format!("https://sts.windows.net/{}/", self.tenant_id),
            ],
        )?;
        self.check_claims(id, access, nonce)
    }

    async fn fetch_jwks(&self) -> Result<Jwks, String> {
        self.http
            .get(format!("{}/discovery/v2.0/keys", self.authority()))
            .send()
            .await
            .map_err(|e| format!("Schlüssel von Entra ID nicht abrufbar: {e}"))?
            .json()
            .await
            .map_err(|e| format!("Schlüssel von Entra ID ungültig: {e}"))
    }

    fn verify<T: DeserializeOwned>(
        &self,
        token: &str,
        jwks: &Jwks,
        aud: &[String],
        iss: &[String],
    ) -> Result<T, String> {
        let header =
            jsonwebtoken::decode_header(token).map_err(|e| format!("Token ungültig: {e}"))?;
        if header.alg != Algorithm::RS256 {
            return Err("Token: unerwarteter Algorithmus".into());
        }
        let kid = header.kid.ok_or("Token ohne Schlüssel-ID")?;
        let jwk = jwks
            .keys
            .iter()
            .find(|k| k.kid.as_deref() == Some(kid.as_str()) && k.kty == "RSA")
            .ok_or("Signaturschlüssel des Tokens unbekannt")?;
        let key = DecodingKey::from_rsa_components(
            jwk.n.as_deref().ok_or("Schlüssel ohne Modulus")?,
            jwk.e.as_deref().ok_or("Schlüssel ohne Exponent")?,
        )
        .map_err(|e| e.to_string())?;
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(aud);
        validation.set_issuer(iss);
        validation.leeway = 120;
        jsonwebtoken::decode::<T>(token, &key, &validation)
            .map(|d| d.claims)
            .map_err(|e| format!("Token abgelehnt: {e}"))
    }

    /// Prüft Nonce, Tenant, Benutzer, Scope, MFA und Rolle.
    pub fn check_claims(
        &self,
        id: IdClaims,
        access: AccessClaims,
        nonce: &str,
    ) -> Result<LoggedIn, String> {
        if id.nonce.is_empty()
            || !bool::from(subtle::ConstantTimeEq::ct_eq(
                id.nonce.as_bytes(),
                nonce.as_bytes(),
            ))
        {
            return Err("Anmeldung ungültig (Nonce stimmt nicht)".into());
        }
        if !id.tid.eq_ignore_ascii_case(&self.tenant_id)
            || !access.tid.eq_ignore_ascii_case(&self.tenant_id)
        {
            return Err("Konto gehört nicht zum erlaubten Tenant".into());
        }
        if id.oid.is_empty() || !id.oid.eq_ignore_ascii_case(&access.oid) {
            return Err("ID- und Zugriffstoken gehören nicht zum selben Benutzer".into());
        }
        if !access.scp.split(' ').any(|s| s == "access") {
            return Err("Zugriffstoken ohne Scope «access»".into());
        }
        let upn = id
            .preferred_username
            .or(access.upn)
            .or(access.unique_name)
            .or(id.email)
            .filter(|u| !u.is_empty())
            .ok_or("Token ohne Benutzernamen")?;
        if !access.amr.iter().any(|m| MFA_METHODS.contains(&m.as_str())) {
            return Err(format!(
                "Anmeldung ohne MFA ist nicht erlaubt (Methoden: {}). Entra ID hat keine MFA verlangt – eine Conditional-Access-Richtlinie «MFA erforderlich» für diese App einrichten (siehe README).",
                if access.amr.is_empty() {
                    "keine Angabe".to_string()
                } else {
                    access.amr.join(", ")
                }
            ));
        }
        let role = if access.roles.iter().any(|r| r == ROLE_ADMIN) {
            Role::Admin
        } else if access.roles.iter().any(|r| r == ROLE_READER) {
            Role::Reader
        } else {
            return Err(format!(
                "{upn} hat keine Rolle für die SBC-Verwaltung ({ROLE_ADMIN} oder {ROLE_READER})"
            ));
        };
        Ok(LoggedIn {
            name: id.name.unwrap_or_else(|| upn.clone()),
            upn,
            oid: id.oid,
            role,
            amr: access.amr,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Testschlüssel und -zertifikat (nur für Tests erzeugt, ohne Bedeutung)
    const TEST_KEY: &str = include_str!("../tests/test-key.pem");
    const TEST_CERT: &str = include_str!("../tests/test-cert.pem");
    const TEST_PUB: &str = include_str!("../tests/test-pub.pem");
    const TENANT: &str = "11111111-2222-3333-4444-555555555555";
    const CLIENT: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    const OID: &str = "99999999-0000-0000-0000-000000000001";

    fn pem() -> String {
        format!("{TEST_CERT}\n{TEST_KEY}")
    }

    fn entra() -> Entra {
        Entra::new(
            TENANT.into(),
            CLIENT.into(),
            "https://sbc-admin.example.ch/".into(),
            &pem(),
        )
        .unwrap()
    }

    fn id(nonce: &str) -> IdClaims {
        IdClaims {
            tid: TENANT.into(),
            oid: OID.into(),
            nonce: nonce.into(),
            preferred_username: Some("anna@example.ch".into()),
            email: None,
            name: Some("Anna Muster".into()),
        }
    }

    fn access(amr: &[&str], roles: &[&str]) -> AccessClaims {
        AccessClaims {
            tid: TENANT.into(),
            oid: OID.into(),
            scp: "access".into(),
            amr: amr.iter().map(|s| s.to_string()).collect(),
            roles: roles.iter().map(|s| s.to_string()).collect(),
            upn: None,
            unique_name: None,
        }
    }

    #[test]
    fn config_checks() {
        assert!(Entra::new(
            "kein-guid".into(),
            CLIENT.into(),
            "https://x".into(),
            &pem()
        )
        .is_err());
        assert!(Entra::new(
            TENANT.into(),
            CLIENT.into(),
            "http://sbc.example.ch".into(),
            &pem()
        )
        .is_err());
        assert!(Entra::new(
            TENANT.into(),
            CLIENT.into(),
            "http://localhost:8088".into(),
            &pem()
        )
        .is_ok());
        assert!(Entra::new(TENANT.into(), CLIENT.into(), "https://x".into(), TEST_CERT).is_err());
        let e = entra();
        assert_eq!(e.redirect_uri, "https://sbc-admin.example.ch/auth/callback");
        assert_eq!(e.cert.sha1.len(), 40);
        assert!(e.cert.days_left() > 300);
    }

    #[test]
    fn mfa_required() {
        let e = entra();
        assert!(e
            .check_claims(id("n"), access(&["pwd"], &[ROLE_ADMIN]), "n")
            .is_err());
        assert!(e
            .check_claims(id("n"), access(&[], &[ROLE_ADMIN]), "n")
            .is_err());
        assert!(e
            .check_claims(id("n"), access(&["pwd", "mfa"], &[ROLE_ADMIN]), "n")
            .is_ok());
        assert!(e
            .check_claims(id("n"), access(&["fido"], &[ROLE_ADMIN]), "n")
            .is_ok());
        assert!(e
            .check_claims(id("n"), access(&["ngcmfa"], &[ROLE_ADMIN]), "n")
            .is_ok());
    }

    #[test]
    fn roles() {
        let e = entra();
        assert_eq!(
            e.check_claims(id("n"), access(&["mfa"], &[ROLE_ADMIN]), "n")
                .unwrap()
                .role,
            Role::Admin
        );
        assert_eq!(
            e.check_claims(id("n"), access(&["mfa"], &[ROLE_READER]), "n")
                .unwrap()
                .role,
            Role::Reader
        );
        assert_eq!(
            e.check_claims(id("n"), access(&["mfa"], &[ROLE_READER, ROLE_ADMIN]), "n")
                .unwrap()
                .role,
            Role::Admin
        );
        assert!(e.check_claims(id("n"), access(&["mfa"], &[]), "n").is_err());
        assert!(e
            .check_claims(id("n"), access(&["mfa"], &["Andere.Rolle"]), "n")
            .is_err());
    }

    #[test]
    fn nonce_tenant_user_scope() {
        let e = entra();
        assert!(e
            .check_claims(id("n1"), access(&["mfa"], &[ROLE_ADMIN]), "n2")
            .is_err());
        let mut a = access(&["mfa"], &[ROLE_ADMIN]);
        a.tid = "00000000-0000-0000-0000-000000000000".into();
        assert!(e.check_claims(id("n"), a, "n").is_err());
        let mut a = access(&["mfa"], &[ROLE_ADMIN]);
        a.oid = "00000000-0000-0000-0000-000000000009".into();
        assert!(e.check_claims(id("n"), a, "n").is_err());
        let mut a = access(&["mfa"], &[ROLE_ADMIN]);
        a.scp = "User.Read".into();
        assert!(e.check_claims(id("n"), a, "n").is_err());
    }

    #[test]
    fn client_assertion_is_signed_jwt() {
        let e = entra();
        let jwt = e.client_assertion().unwrap();
        let header = jsonwebtoken::decode_header(&jwt).unwrap();
        assert_eq!(header.alg, Algorithm::RS256);
        assert_eq!(header.x5t.as_deref(), Some(e.x5t.as_str()));
        assert!(header.x5t_s256.is_some());
        let mut v = Validation::new(Algorithm::RS256);
        v.set_audience(&[format!(
            "https://login.microsoftonline.com/{TENANT}/oauth2/v2.0/token"
        )]);
        v.set_issuer(&[CLIENT]);
        let data = jsonwebtoken::decode::<serde_json::Value>(
            &jwt,
            &DecodingKey::from_rsa_pem(TEST_PUB.as_bytes()).unwrap(),
            &v,
        )
        .unwrap();
        assert_eq!(data.claims["sub"], CLIENT);
    }

    #[test]
    fn authorize_url() {
        let e = entra();
        let url = e.authorize_url("st", "no", "verifier-abc", false);
        assert!(url.starts_with(&format!(
            "https://login.microsoftonline.com/{TENANT}/oauth2/v2.0/authorize?"
        )));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains(&format!(
            "code_challenge={}",
            pkce_challenge("verifier-abc")
        )));
        assert!(url.contains("redirect_uri=https%3A%2F%2Fsbc-admin.example.ch%2Fauth%2Fcallback"));
        assert!(url.contains(&format!("api%3A%2F%2F{CLIENT}%2Faccess")));
        assert!(e
            .authorize_url("st", "no", "v", true)
            .contains("prompt=login"));
    }
}
