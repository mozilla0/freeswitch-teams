//! Konfiguration aus Umgebungsvariablen (gleiche .env wie FreeSWITCH).
//! Anmeldung ausschliesslich über Microsoft Entra ID mit MFA.

use std::{env, net::SocketAddr, path::PathBuf};

#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub esl_addr: String,
    pub esl_password: String,
    pub session_secret: Vec<u8>,
    pub cookie_secure: bool,
    pub settings_file: PathBuf,
    pub cert_info_file: PathBuf,
    pub log_level: String,
    pub sbc_fqdn: String,
    pub public_url: String,
    pub entra_tenant_id: String,
    pub entra_client_id: String,
    /// PEM mit Zertifikat und privatem Schlüssel
    pub entra_cert_file: PathBuf,
    /// Verzeichnis für den Anrufverlauf
    pub cdr_dir: PathBuf,
    /// Aufbewahrung des Anrufverlaufs in Tagen (0 = aus, höchstens 30)
    pub cdr_retention_days: u32,
    /// Hochverfügbarkeit (leer = einzelner SBC)
    pub cluster: Option<ClusterConfig>,
    /// Gesprächsaufzeichnung: lokales Verzeichnis, Upload-Ziel und Aufbewahrung ohne Upload
    pub recording_dir: PathBuf,
    pub recording_upload_url: Option<String>,
    pub recording_upload_auth: Option<String>,
    pub recording_local_days: u32,
}

#[derive(Clone)]
pub struct ClusterConfig {
    pub role: crate::cluster::NodeRole,
    pub name: String,
    pub peer_url: Option<String>,
    /// Adresse der Knoten-Schnittstelle (nur der Sekundärknoten braucht sie zwingend)
    pub bind: Option<SocketAddr>,
    pub key: String,
    pub no_sync: Vec<String>,
}

fn cluster_from_env() -> Result<Option<ClusterConfig>, String> {
    use crate::cluster::NodeRole;
    let role = match var("CLUSTER_ROLE").as_deref() {
        None => return Ok(None),
        Some("primary") => NodeRole::Primary,
        Some("secondary") => NodeRole::Secondary,
        Some(other) => {
            return Err(format!(
                "CLUSTER_ROLE «{other}» ist ungültig (primary, secondary oder leer)"
            ))
        }
    };
    let key = var("CLUSTER_KEY")
        .ok_or("CLUSTER_KEY ist nicht gesetzt (gleicher Wert auf beiden Knoten)")?;
    if key.len() < 32 {
        return Err(
            "CLUSTER_KEY muss mindestens 32 Zeichen lang sein (openssl rand -hex 32)".into(),
        );
    }
    let peer_url = var("CLUSTER_PEER_URL");
    if role == NodeRole::Primary && peer_url.is_none() {
        return Err("CLUSTER_PEER_URL ist nicht gesetzt (Adresse der Knoten-Schnittstelle des Sekundärknotens)".into());
    }
    let bind = match var("CLUSTER_BIND") {
        Some(b) => Some(
            b.parse()
                .map_err(|e| format!("CLUSTER_BIND ist ungültig: {e}"))?,
        ),
        None if role == NodeRole::Secondary => {
            return Err("CLUSTER_BIND ist nicht gesetzt (z. B. 10.10.0.2:8089)".into())
        }
        None => None,
    };
    let no_sync = var("CLUSTER_NO_SYNC")
        .unwrap_or_else(|| "PROVIDER_USERNAME,PROVIDER_PASSWORD".into())
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    Ok(Some(ClusterConfig {
        role,
        name: var("CLUSTER_NAME").unwrap_or_else(|| {
            match role {
                NodeRole::Primary => "sbc1",
                NodeRole::Secondary => "sbc2",
            }
            .into()
        }),
        peer_url,
        bind,
        key,
        no_sync,
    }))
}

fn var(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let bind = var("GUI_BIND")
            .unwrap_or_else(|| "127.0.0.1:8088".into())
            .parse()
            .map_err(|e| format!("GUI_BIND ist ungültig: {e}"))?;

        let esl_password = var("ESL_PASSWORD").ok_or("ESL_PASSWORD ist nicht gesetzt")?;
        let public_url = var("GUI_PUBLIC_URL")
            .ok_or("GUI_PUBLIC_URL ist nicht gesetzt (z. B. https://sbc-admin.example.ch)")?;
        let entra_tenant_id = var("ENTRA_TENANT_ID").ok_or("ENTRA_TENANT_ID ist nicht gesetzt")?;
        let entra_client_id = var("ENTRA_CLIENT_ID").ok_or("ENTRA_CLIENT_ID ist nicht gesetzt")?;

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

        // Kein Client-Secret: die App meldet sich nur mit Zertifikat an
        for key in [
            "ENTRA_CLIENT_SECRET",
            "CLIENT_SECRET",
            "GUI_CLIENT_SECRET",
            "GUI_OIDC_SECRET",
        ] {
            if var(key).is_some() {
                return Err(format!(
                    "{key} ist gesetzt. Client-Secrets werden nicht unterstützt – die Anmeldung bei Entra ID erfolgt nur mit Zertifikat (ENTRA_CERT_FILE). Bitte {key} entfernen und das Secret in Entra ID löschen."
                ));
            }
        }

        let cdr_retention_days = match var("CDR_RETENTION_DAYS") {
            None => 30,
            Some(v) => v
                .parse::<u32>()
                .ok()
                .filter(|d| *d <= crate::cdr::MAX_RETENTION_DAYS)
                .ok_or("CDR_RETENTION_DAYS muss eine Zahl von 0 bis 30 sein")?,
        };

        let recording_upload_url = var("RECORDING_UPLOAD_URL");
        if let Some(u) = &recording_upload_url {
            let local = u.starts_with("http://127.0.0.1") || u.starts_with("http://localhost");
            if !u.starts_with("https://") && !local {
                return Err("RECORDING_UPLOAD_URL muss mit https:// beginnen (Aufnahmen sind Personendaten)".into());
            }
        }
        let recording_local_days = match var("RECORDING_LOCAL_DAYS") {
            None => 7,
            Some(v) => v
                .parse::<u32>()
                .ok()
                .filter(|d| (1..=30).contains(d))
                .ok_or("RECORDING_LOCAL_DAYS muss eine Zahl von 1 bis 30 sein")?,
        };

        Ok(Self {
            bind,
            esl_addr: format!(
                "{}:{}",
                var("ESL_HOST").unwrap_or_else(|| "127.0.0.1".into()),
                var("ESL_PORT").unwrap_or_else(|| "8021".into())
            ),
            esl_password,
            session_secret,
            // Secure-Cookies, sobald die Oberfläche über HTTPS erreichbar ist
            cookie_secure: public_url.starts_with("https://"),
            settings_file: var("SETTINGS_FILE")
                .unwrap_or_else(|| "/var/lib/freeswitch-teams/settings.env".into())
                .into(),
            cert_info_file: var("CERT_INFO_FILE")
                .unwrap_or_else(|| "/var/lib/freeswitch-teams/cert-info.json".into())
                .into(),
            log_level: var("GUI_LOG_LEVEL").unwrap_or_else(|| "info".into()),
            sbc_fqdn: var("SBC_FQDN").unwrap_or_default(),
            public_url,
            entra_tenant_id,
            entra_client_id,
            entra_cert_file: var("ENTRA_CERT_FILE")
                .unwrap_or_else(|| "/run/secrets/entra_cert".into())
                .into(),
            cdr_dir: var("CDR_DIR")
                .unwrap_or_else(|| "/var/lib/freeswitch-teams/cdr".into())
                .into(),
            cdr_retention_days,
            cluster: cluster_from_env()?,
            recording_dir: var("RECORDING_DIR")
                .unwrap_or_else(|| "/var/lib/freeswitch-teams/recordings".into())
                .into(),
            recording_upload_url,
            recording_upload_auth: var("RECORDING_UPLOAD_AUTH"),
            recording_local_days,
        })
    }
}
