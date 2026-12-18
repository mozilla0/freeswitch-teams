//! Anbindung an ein externes Aufzeichnungssystem.
//!
//! FreeSWITCH legt Aufnahmen ausgewählter Nummern als WAV im gemeinsamen Verzeichnis ab
//! (`<uhrzeit>_<uuid>.wav`). Dieser Dienst lädt jede fertige Aufnahme zusammen mit den
//! Metadaten aus dem Anrufverlauf per HTTPS (multipart/form-data) hoch und löscht sie
//! danach. Klappt der Upload nicht, wird es später erneut versucht; nach
//! RECORDING_LOCAL_DAYS Tagen wird die Aufnahme auch ohne Upload gelöscht, damit
//! keine Personendaten liegen bleiben.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::{fs, sync::Mutex};

use crate::{cdr::CdrStore, config::Config};

/// Eine Aufnahme gilt als fertig, wenn sie so lange nicht mehr geschrieben wurde.
/// FreeSWITCH schreibt während des Gesprächs laufend (auch Stille).
const SETTLE_SECS: u64 = 20;
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Default, Clone)]
struct State {
    last_upload: Option<i64>,
    last_error: Option<String>,
}

pub struct Uploader {
    dir: PathBuf,
    url: Option<String>,
    auth: Option<String>,
    local_days: u64,
    node: String,
    http: reqwest::Client,
    state: Mutex<State>,
    graph: Arc<crate::graph::Graph>,
    settings_file: PathBuf,
}

/// Bibliothek für die Aufnahmen auf der SharePoint-Site
pub const SHAREPOINT_LIBRARY: &str = "Aufzeichnungen";

impl Uploader {
    pub fn new(cfg: &Config, graph: Arc<crate::graph::Graph>) -> Arc<Self> {
        Arc::new(Self {
            graph,
            settings_file: cfg.settings_file.clone(),
            dir: cfg.recording_dir.clone(),
            url: cfg.recording_upload_url.clone(),
            auth: cfg.recording_upload_auth.clone(),
            local_days: u64::from(cfg.recording_local_days),
            node: cfg
                .cluster
                .as_ref()
                .map(|c| c.name.clone())
                .unwrap_or_default(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(300))
                .build()
                .expect("HTTP-Client"),
            state: Mutex::new(State::default()),
        })
    }

    /// SharePoint-Site aus den Einstellungen (leer = keine Ablage in SharePoint)
    fn sharepoint_site(&self) -> Option<String> {
        crate::settings::effective(&self.settings_file)
            .get("RECORDING_SHAREPOINT_SITE")
            .map(|(v, _)| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }

    pub fn spawn(self: &Arc<Self>, cdr: Arc<CdrStore>) {
        if self.url.is_none() && self.sharepoint_site().is_none() {
            tracing::info!(
                "Gesprächsaufzeichnung: kein Upload-Ziel (RECORDING_UPLOAD_URL) – Aufnahmen bleiben höchstens {} Tage lokal",
                self.local_days
            );
        }
        let up = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if let Err(e) = up.run_once(&cdr).await {
                    tracing::warn!("Gesprächsaufzeichnung: {e}");
                    up.state.lock().await.last_error = Some(e);
                }
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
        });
    }

    /// Fertige Aufnahmen (Pfad, Alter in Sekunden), älteste zuerst.
    async fn finished(&self) -> Vec<(PathBuf, u64)> {
        let mut out = Vec::new();
        let Ok(mut rd) = fs::read_dir(&self.dir).await else {
            return out;
        };
        let now = SystemTime::now();
        while let Ok(Some(e)) = rd.next_entry().await {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("wav") {
                continue;
            }
            let Ok(meta) = e.metadata().await else {
                continue;
            };
            let age = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if age >= SETTLE_SECS {
                out.push((path, age));
            }
        }
        out.sort_by_key(|(_, age)| std::cmp::Reverse(*age));
        out
    }

    /// UUIDs der Aufnahmen, die noch auf diesem Knoten liegen
    pub async fn local_uuids(&self) -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
        let Ok(mut rd) = fs::read_dir(&self.dir).await else {
            return out;
        };
        while let Ok(Some(e)) = rd.next_entry().await {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".wav") {
                let u = uuid_from_name(&name);
                if !u.is_empty() {
                    out.insert(u);
                }
            }
        }
        out
    }

    /// Pfad der Aufnahme zu einer Gesprächs-UUID, falls noch vorhanden
    pub async fn find(&self, uuid: &str) -> Option<PathBuf> {
        if uuid.is_empty() || !uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return None;
        }
        let mut rd = fs::read_dir(&self.dir).await.ok()?;
        while let Ok(Some(e)) = rd.next_entry().await {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".wav") && uuid_from_name(&name) == uuid {
                return Some(e.path());
            }
        }
        None
    }

    pub async fn status(&self) -> Value {
        let pending = self.finished().await.len();
        let st = self.state.lock().await.clone();
        json!({
            "upload_configured": self.url.is_some() || self.sharepoint_site().is_some(),
            "target": if self.sharepoint_site().is_some() { "sharepoint" } else if self.url.is_some() { "url" } else { "" },
            "directory": self.graph.status().await,
            "pending": pending,
            "last_upload": st.last_upload,
            "last_error": st.last_error,
            "local_days": self.local_days,
        })
    }

    async fn run_once(&self, cdr: &CdrStore) -> Result<(), String> {
        for (path, age) in self.finished().await {
            if age > self.local_days * 86_400 {
                fs::remove_file(&path).await.map_err(|e| e.to_string())?;
                tracing::warn!(
                    "Gesprächsaufzeichnung: {} nach {} Tagen ohne Upload gelöscht",
                    file_name(&path),
                    self.local_days
                );
                continue;
            }
            if let Some(site) = self.sharepoint_site() {
                self.upload_sharepoint(&site, &path, cdr).await?;
            } else if self.url.is_some() {
                self.upload(&path, cdr).await?;
            } else {
                continue;
            }
            fs::remove_file(&path).await.map_err(|e| e.to_string())?;
            let mut st = self.state.lock().await;
            st.last_upload = Some(chrono::Utc::now().timestamp());
            st.last_error = None;
            tracing::info!("Gesprächsaufzeichnung: {} übertragen", file_name(&path));
        }
        Ok(())
    }

    /// Aufnahme in die SharePoint-Bibliothek legen, Metadaten setzen und dem
    /// beteiligten Teams-Benutzer Leserecht geben.
    async fn upload_sharepoint(
        &self,
        site: &str,
        path: &Path,
        cdr: &CdrStore,
    ) -> Result<(), String> {
        let size = fs::metadata(path).await.map_err(|e| e.to_string())?.len();
        if size > MAX_FILE_BYTES {
            return Err(format!("{} ist zu gross ({size} Bytes)", file_name(path)));
        }
        let data = fs::read(path).await.map_err(|e| e.to_string())?;
        let name = file_name(path);
        let uuid = uuid_from_name(&name);
        let call = cdr.find(&uuid).await;
        let (_, drive) = self.graph.drive(site, SHAREPOINT_LIBRARY).await?;
        // Ordner pro Monat: «20261218-143012_…» -> 2026/12/
        let folder = if name.len() >= 6 && name[..6].chars().all(|c| c.is_ascii_digit()) {
            format!("{}/{}/", &name[..4], &name[4..6])
        } else {
            String::new()
        };
        let item = self
            .graph
            .upload(&drive, &format!("{folder}{name}"), &data)
            .await?;
        // Teams-Seite des Gesprächs bestimmt, wer die Aufnahme sehen darf
        let (teams_number, direction) = match &call {
            Some(c) if c.direction == "teams-provider" => (c.from.clone(), "Teams → Provider"),
            Some(c) if c.direction == "provider-teams" => (c.to.clone(), "Provider → Teams"),
            Some(c) => (c.to.clone(), "Weiterleitung"),
            None => (String::new(), ""),
        };
        let user = if teams_number.is_empty() {
            None
        } else {
            self.graph.user_for_number(&teams_number).await
        };
        let mut fields = json!({
            "GespraechsId": uuid,
            "Knoten": self.node,
            "TeamsNummer": teams_number,
            "Richtung": direction,
            "TeamsBenutzer": user.as_ref().map(|u| u.upn.clone()).unwrap_or_default(),
            "TeamsName": user.as_ref().map(|u| u.name.clone()).unwrap_or_default(),
        });
        if let Some(c) = &call {
            fields["Von"] = json!(c.from);
            fields["Nach"] = json!(c.to);
            fields["Dauer"] = json!(c.billsec);
            if let Some(t) = chrono::DateTime::from_timestamp(c.start, 0) {
                fields["Beginn"] = json!(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
            }
        }
        let mut problems = Vec::new();
        if let Err(e) = self.graph.set_fields(&drive, &item, &fields).await {
            problems.push(format!("Metadaten: {e}"));
        }
        match &user {
            Some(u) => {
                if let Err(e) = self.graph.grant_read(&drive, &item, u).await {
                    problems.push(format!("Berechtigung für {}: {e}", u.upn));
                }
            }
            None => problems.push(format!(
                "kein Teams-Benutzer zur Nummer «{teams_number}» gefunden – nur Admins sehen die Aufnahme"
            )),
        }
        if !problems.is_empty() {
            let msg = format!("{name}: {}", problems.join("; "));
            tracing::warn!("Gesprächsaufzeichnung: {msg}");
            self.state.lock().await.last_error = Some(msg);
        }
        Ok(())
    }

    async fn upload(&self, path: &Path, cdr: &CdrStore) -> Result<(), String> {
        let url = self.url.as_deref().ok_or("Kein Upload-Ziel")?;
        let size = fs::metadata(path).await.map_err(|e| e.to_string())?.len();
        if size > MAX_FILE_BYTES {
            return Err(format!("{} ist zu gross ({size} Bytes)", file_name(path)));
        }
        let audio = fs::read(path).await.map_err(|e| e.to_string())?;
        let name = file_name(path);
        let uuid = uuid_from_name(&name);
        let call = cdr.find(&uuid).await;
        let metadata = json!({
            "file": name,
            "uuid": uuid,
            "node": self.node,
            "size": size,
            "sha256": hex(&Sha256::digest(&audio)),
            "format": "audio/wav; Stereo: links Anrufer bzw. Teams-Benutzer (A-Seite), rechts Gegenseite",
            "call": call,
        });
        let form = reqwest::multipart::Form::new()
            .part(
                "metadata",
                reqwest::multipart::Part::text(metadata.to_string())
                    .mime_str("application/json")
                    .map_err(|e| e.to_string())?,
            )
            .part(
                "audio",
                reqwest::multipart::Part::bytes(audio)
                    .file_name(name.clone())
                    .mime_str("audio/wav")
                    .map_err(|e| e.to_string())?,
            );
        let mut req = self.http.post(url).multipart(form);
        if let Some(auth) = &self.auth {
            req = req.header(reqwest::header::AUTHORIZATION, auth);
        }
        let res = req
            .send()
            .await
            .map_err(|e| format!("Upload von {name} fehlgeschlagen: {e}"))?;
        if !res.status().is_success() {
            return Err(format!(
                "Upload von {name} abgelehnt: HTTP {}",
                res.status()
            ));
        }
        Ok(())
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// «20261218-143012_<uuid>.wav» -> «<uuid>»
fn uuid_from_name(name: &str) -> String {
    name.trim_end_matches(".wav")
        .split_once('_')
        .map(|(_, u)| u.to_string())
        .unwrap_or_default()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_from_file_name() {
        assert_eq!(
            uuid_from_name("20261218-143012_3f2a6c1e-0000-4000-8000-000000000001.wav"),
            "3f2a6c1e-0000-4000-8000-000000000001"
        );
        assert_eq!(uuid_from_name("kaputt.wav"), "");
    }
}
