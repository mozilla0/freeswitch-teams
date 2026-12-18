//! Konfiguration aus Umgebungsvariablen (gleiche .env wie FreeSWITCH).

use std::{env, net::SocketAddr, path::PathBuf};

#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub esl_addr: String,
    pub esl_password: String,
    pub user: String,
    pub password_hash: String,
    pub session_secret: Vec<u8>,
    pub session_hours: i64,
    pub cookie_secure: bool,
    pub settings_file: PathBuf,
    pub cert_info_file: PathBuf,
    pub log_level: String,
    pub sbc_fqdn: String,
}

fn var(key: &str) -> Option<String> {
    env::var(key).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let bind = var("GUI_BIND")
            .unwrap_or_else(|| "127.0.0.1:8088".into())
            .parse()
            .map_err(|e| format!("GUI_BIND ist ungültig: {e}"))?;

        let esl_password = var("ESL_PASSWORD").ok_or("ESL_PASSWORD ist nicht gesetzt")?;
        let password_hash = var("GUI_PASSWORD_HASH").ok_or(
            "GUI_PASSWORD_HASH ist nicht gesetzt (erzeugen mit: docker compose run --rm gui hash-password)",
        )?;
        if !password_hash.starts_with("$argon2") {
            return Err("GUI_PASSWORD_HASH ist kein Argon2-Hash".into());
        }

        let session_secret = match var("GUI_SESSION_SECRET") {
            Some(s) if s.len() >= 32 => s.into_bytes(),
            Some(_) => return Err("GUI_SESSION_SECRET muss mindestens 32 Zeichen lang sein".into()),
            None => {
                // Zufällig pro Start: Sitzungen enden beim Neustart der GUI
                use rand::RngCore;
                let mut buf = vec![0u8; 32];
                rand::thread_rng().fill_bytes(&mut buf);
                buf
            }
        };

        let session_hours = var("GUI_SESSION_HOURS")
            .map(|v| v.parse::<i64>().map_err(|_| "GUI_SESSION_HOURS muss eine Zahl sein".to_string()))
            .transpose()?
            .unwrap_or(12)
            .clamp(1, 24 * 30);

        Ok(Self {
            bind,
            esl_addr: format!(
                "{}:{}",
                var("ESL_HOST").unwrap_or_else(|| "127.0.0.1".into()),
                var("ESL_PORT").unwrap_or_else(|| "8021".into())
            ),
            esl_password,
            user: var("GUI_USER").unwrap_or_else(|| "admin".into()),
            password_hash,
            session_secret,
            session_hours,
            cookie_secure: var("GUI_COOKIE_SECURE").map(|v| v != "false").unwrap_or(true),
            settings_file: var("SETTINGS_FILE")
                .unwrap_or_else(|| "/var/lib/freeswitch-teams/settings.env".into())
                .into(),
            cert_info_file: var("CERT_INFO_FILE")
                .unwrap_or_else(|| "/var/lib/freeswitch-teams/cert-info.json".into())
                .into(),
            log_level: var("GUI_LOG_LEVEL").unwrap_or_else(|| "info".into()),
            sbc_fqdn: var("SBC_FQDN").unwrap_or_default(),
        })
    }
}
