//! Microsoft Graph: Rufnummern der Teams-Benutzer, Mitglieder der Entra-Gruppe für die
//! Aufzeichnung per Tastenkombination und Ablage der Aufnahmen in SharePoint.
//!
//! Die App meldet sich mit ihrem Zertifikat an (Client Credentials). Benötigte
//! Anwendungsberechtigungen: TeamsTelephoneNumber.Read.All, GroupMember.Read.All,
//! User.Read.All und für die Ablage Sites.Selected (nur für die eine Site freigegeben).
//! Für Warnungen per E-Mail das Exchange-Recht «Application Mail.Send», beschränkt auf das
//! Absenderpostfach (RBAC für Anwendungen, keine tenantweite Graph-Berechtigung).

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::oidc::Entra;

const GRAPH: &str = "https://graph.microsoft.com/v1.0";
/// Grösse eines Upload-Blocks (Vielfaches von 320 KiB, wie von Graph verlangt)
const CHUNK: usize = 320 * 1024 * 16;

#[derive(Clone, Debug, Default)]
pub struct TeamsUser {
    pub id: String,
    pub upn: String,
    pub name: String,
}

#[derive(Default)]
struct Directory {
    /// Rufnummer (+41…) -> Objekt-ID des Benutzers
    numbers: HashMap<String, String>,
    users: HashMap<String, TeamsUser>,
    /// Nummern der Mitglieder der Aufzeichnungsgruppe (None = keine Gruppe eingestellt)
    group_numbers: Option<Vec<String>>,
    synced_at: Option<i64>,
    error: Option<String>,
}

pub struct Graph {
    entra: Arc<Entra>,
    http: reqwest::Client,
    token: Mutex<Option<(String, i64)>>,
    dir: Mutex<Directory>,
    /// Site-URL -> (Site-ID, Bibliotheks-ID)
    drives: Mutex<HashMap<String, (String, String)>>,
}

/// «tel:+41 44 123» -> «+4144123»
pub fn normalize_number(n: &str) -> String {
    let n = n.trim().trim_start_matches("tel:");
    let n = n.split(';').next().unwrap_or("");
    let plus = n.starts_with('+');
    let digits: String = n.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return String::new();
    }
    if plus {
        format!("+{digits}")
    } else {
        digits
    }
}

/// Regex für den Dialplan (passt auf +41… und 41…); leer = niemand
pub fn numbers_regex(numbers: &[String]) -> String {
    let list: Vec<String> = numbers
        .iter()
        .map(|n| n.trim_start_matches('+').to_string())
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .collect();
    if list.is_empty() {
        "(?!)".into()
    } else {
        format!("^\\+?(?:{})$", list.join("|"))
    }
}

impl Graph {
    pub fn new(entra: Arc<Entra>) -> Arc<Self> {
        Arc::new(Self {
            entra,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .expect("HTTP-Client"),
            token: Mutex::new(None),
            dir: Mutex::new(Directory::default()),
            drives: Mutex::new(HashMap::new()),
        })
    }

    async fn token(&self) -> Result<String, String> {
        let mut t = self.token.lock().await;
        let now = chrono::Utc::now().timestamp();
        if let Some((tok, exp)) = t.as_ref() {
            if *exp - 120 > now {
                return Ok(tok.clone());
            }
        }
        let (tok, exp) = self.entra.app_token().await?;
        *t = Some((tok.clone(), exp));
        Ok(tok)
    }

    async fn request(
        &self,
        method: reqwest::Method,
        url: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let url = if url.starts_with("https://") {
            url.to_string()
        } else {
            format!("{GRAPH}{url}")
        };
        let mut req = self
            .http
            .request(method, &url)
            .bearer_auth(self.token().await?);
        if let Some(b) = body {
            req = req.json(b);
        }
        let res = req.send().await.map_err(|e| format!("Graph: {e}"))?;
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            let msg = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().map(String::from))
                .unwrap_or_else(|| text.chars().take(200).collect());
            return Err(format!("Graph {}: {msg}", status.as_u16()));
        }
        if text.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).map_err(|e| format!("Graph: ungültige Antwort ({e})"))
    }

    async fn get_all(&self, url: &str) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        let mut next = Some(url.to_string());
        while let Some(u) = next {
            let v = self.request(reqwest::Method::GET, &u, None).await?;
            out.extend(v["value"].as_array().cloned().unwrap_or_default());
            next = v["@odata.nextLink"].as_str().map(String::from);
            if out.len() > 50_000 {
                break;
            }
        }
        Ok(out)
    }

    /// Rufnummern und Gruppenmitglieder neu einlesen
    pub async fn sync(&self, group: Option<&str>) -> Result<(), String> {
        let assignments = self
            .get_all("/admin/teams/telephoneNumberManagement/numberAssignments?$select=telephoneNumber,assignmentTargetId,assignmentStatus")
            .await
            .map_err(|e| format!("Rufnummern lesen (TeamsTelephoneNumber.Read.All): {e}"))?;
        let mut numbers = HashMap::new();
        for a in &assignments {
            let num = normalize_number(a["telephoneNumber"].as_str().unwrap_or(""));
            let target = a["assignmentTargetId"].as_str().unwrap_or("");
            if !num.is_empty() && !target.is_empty() {
                numbers.insert(num, target.to_string());
            }
        }
        let group_numbers = match group.filter(|g| !g.is_empty()) {
            None => None,
            Some(g) => {
                let members = self
                    .get_all(&format!(
                        "/groups/{g}/transitiveMembers/microsoft.graph.user?$select=id"
                    ))
                    .await
                    .map_err(|e| format!("Gruppe lesen (GroupMember.Read.All): {e}"))?;
                let ids: HashSet<String> = members
                    .iter()
                    .filter_map(|m| m["id"].as_str().map(String::from))
                    .collect();
                let mut list: Vec<String> = numbers
                    .iter()
                    .filter(|(_, id)| ids.contains(*id))
                    .map(|(n, _)| n.clone())
                    .collect();
                list.sort();
                Some(list)
            }
        };
        let mut d = self.dir.lock().await;
        d.numbers = numbers;
        d.group_numbers = group_numbers;
        d.synced_at = Some(chrono::Utc::now().timestamp());
        d.error = None;
        Ok(())
    }

    pub async fn set_error(&self, e: String) {
        self.dir.lock().await.error = Some(e);
    }

    pub async fn group_numbers(&self) -> Option<Vec<String>> {
        self.dir.lock().await.group_numbers.clone()
    }

    pub async fn status(&self) -> Value {
        let d = self.dir.lock().await;
        json!({
            "numbers": d.numbers.len(),
            "group_numbers": d.group_numbers.as_ref().map(Vec::len),
            "synced_at": d.synced_at,
            "error": d.error,
        })
    }

    /// Teams-Benutzer zu einer Rufnummer (für die Berechtigung auf der Aufnahme)
    pub async fn user_for_number(&self, number: &str) -> Option<TeamsUser> {
        let num = normalize_number(number);
        let alt = if num.starts_with('+') {
            num.clone()
        } else {
            format!("+{num}")
        };
        let id = {
            let d = self.dir.lock().await;
            if let Some(u) = d.numbers.get(&alt).and_then(|id| d.users.get(id)).cloned() {
                return Some(u);
            }
            d.numbers.get(&alt).cloned()?
        };
        let v = self
            .request(
                reqwest::Method::GET,
                &format!("/users/{id}?$select=id,userPrincipalName,displayName"),
                None,
            )
            .await
            .ok()?;
        let u = TeamsUser {
            id: id.clone(),
            upn: v["userPrincipalName"].as_str().unwrap_or("").to_string(),
            name: v["displayName"].as_str().unwrap_or("").to_string(),
        };
        self.dir.lock().await.users.insert(id, u.clone());
        Some(u)
    }

    // -----------------------------------------------------------------------
    // SharePoint
    // -----------------------------------------------------------------------

    /// Site und Bibliothek auflösen (z. B. https://firma.sharepoint.com/sites/app-callrecording)
    pub async fn drive(&self, site_url: &str, library: &str) -> Result<(String, String), String> {
        let key = format!("{site_url}|{library}");
        if let Some(d) = self.drives.lock().await.get(&key) {
            return Ok(d.clone());
        }
        let u = reqwest::Url::parse(site_url).map_err(|e| format!("Site-URL: {e}"))?;
        let host = u.host_str().ok_or("Site-URL ohne Host")?;
        let path = u.path().trim_end_matches('/');
        let site = self
            .request(reqwest::Method::GET, &format!("/sites/{host}:{path}"), None)
            .await
            .map_err(|e| format!("Site {site_url} (Sites.Selected freigegeben?): {e}"))?;
        let site_id = site["id"].as_str().ok_or("Site ohne ID")?.to_string();
        let drives = self
            .get_all(&format!("/sites/{site_id}/drives?$select=id,name"))
            .await?;
        let drive = drives
            .iter()
            .find(|d| d["name"].as_str() == Some(library))
            .and_then(|d| d["id"].as_str())
            .ok_or_else(|| format!("Bibliothek «{library}» nicht gefunden"))?
            .to_string();
        let r = (site_id, drive);
        self.drives.lock().await.insert(key, r.clone());
        Ok(r)
    }

    /// Datei hochladen (Upload-Sitzung, in Blöcken); liefert die Element-ID
    pub async fn upload(&self, drive: &str, path: &str, data: &[u8]) -> Result<String, String> {
        let session = self
            .request(
                reqwest::Method::POST,
                &format!("/drives/{drive}/root:/{path}:/createUploadSession"),
                Some(&json!({ "item": { "@microsoft.graph.conflictBehavior": "replace" } })),
            )
            .await?;
        let url = session["uploadUrl"]
            .as_str()
            .ok_or("Graph: keine Upload-URL")?
            .to_string();
        let total = data.len();
        let mut start = 0;
        let mut last = Value::Null;
        while start < total {
            let end = (start + CHUNK).min(total);
            // Die Upload-URL ist vorab signiert: kein Authorization-Header
            let res = self
                .http
                .put(&url)
                .header(
                    "Content-Range",
                    format!("bytes {start}-{}/{total}", end - 1),
                )
                .body(data[start..end].to_vec())
                .send()
                .await
                .map_err(|e| format!("Upload: {e}"))?;
            let status = res.status();
            let text = res.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(format!(
                    "Upload {}: {}",
                    status.as_u16(),
                    text.chars().take(200).collect::<String>()
                ));
            }
            if !text.is_empty() {
                last = serde_json::from_str(&text).unwrap_or(Value::Null);
            }
            start = end;
        }
        last["id"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| "Upload: keine Element-ID erhalten".into())
    }

    /// Spalten der Bibliothek setzen
    pub async fn set_fields(&self, drive: &str, item: &str, fields: &Value) -> Result<(), String> {
        self.request(
            reqwest::Method::PATCH,
            &format!("/drives/{drive}/items/{item}/listItem/fields"),
            Some(fields),
        )
        .await
        .map(|_| ())
    }

    /// Text-E-Mail aus dem Postfach `from` (ohne Kopie in «Gesendete Elemente»)
    pub async fn send_mail(
        &self,
        from: &str,
        to: &[String],
        subject: &str,
        body: &str,
    ) -> Result<(), String> {
        if !crate::settings::valid_mail(from) || to.iter().any(|t| !crate::settings::valid_mail(t))
        {
            return Err("ungültige E-Mail-Adresse".into());
        }
        self.request(
            reqwest::Method::POST,
            &format!("/users/{from}/sendMail"),
            Some(&json!({
                "message": {
                    "subject": subject,
                    "body": { "contentType": "Text", "content": body },
                    "toRecipients": to.iter().map(|a| json!({ "emailAddress": { "address": a } })).collect::<Vec<_>>(),
                },
                "saveToSentItems": false,
            })),
        )
        .await
        .map(|_| ())
    }

    /// Leserecht für einen Benutzer auf eine Datei (ohne Einladungsmail)
    pub async fn grant_read(
        &self,
        drive: &str,
        item: &str,
        user: &TeamsUser,
    ) -> Result<(), String> {
        self.request(
            reqwest::Method::POST,
            &format!("/drives/{drive}/items/{item}/invite"),
            Some(&json!({
                "requireSignIn": true,
                "sendInvitation": false,
                "roles": ["read"],
                "recipients": [{ "objectId": user.id }],
            })),
        )
        .await
        .map(|_| ())
    }
}

/// Datei mit dem Regex der erlaubten Nummern (liest fs-prepare beim Start von FreeSWITCH)
pub const DTMF_NUMBERS_FILE: &str = "recording-dtmf-numbers";

/// Hintergrund-Aufgabe: Rufnummern und Gruppenmitglieder alle 10 Minuten aus Graph lesen
/// und FreeSWITCH jede Minute mitteilen, wer die Aufzeichnung per Taste starten darf.
pub fn spawn_directory(graph: Arc<Graph>, cfg: crate::config::Config) {
    tokio::spawn(async move {
        let mut last_sync: i64 = 0;
        let mut last_group = String::new();
        loop {
            let eff = crate::settings::effective(&cfg.settings_file);
            let get = |k: &str| {
                eff.get(k)
                    .map(|(v, _)| v.trim().to_string())
                    .unwrap_or_default()
            };
            let group = get("RECORDING_DTMF_GROUP");
            let key = get("RECORDING_DTMF_KEY");
            let sharepoint = get("RECORDING_SHAREPOINT_SITE");
            let needed = (!key.is_empty() && !group.is_empty()) || !sharepoint.is_empty();
            let now = chrono::Utc::now().timestamp();
            if needed && (now - last_sync >= 600 || group != last_group) {
                match graph.sync(Some(group.as_str())).await {
                    Ok(()) => {
                        last_sync = now;
                        last_group = group.clone();
                        if let Some(n) = graph.group_numbers().await {
                            tracing::info!(
                                "Aufzeichnung per Taste: {} Nummern aus der Entra-Gruppe",
                                n.len()
                            );
                        }
                    }
                    Err(e) => {
                        tracing::warn!("Microsoft Graph: {e}");
                        graph.set_error(e).await;
                        last_sync = now - 540; // in einer Minute erneut versuchen
                    }
                }
            }
            // Ohne Gruppe darf jeder; mit Gruppe nur deren Mitglieder (vor dem ersten Abgleich: niemand)
            let regex = if group.is_empty() {
                ".*".to_string()
            } else if last_group == group {
                numbers_regex(&graph.group_numbers().await.unwrap_or_default())
            } else {
                "(?!)".to_string()
            };
            let file = cfg
                .settings_file
                .parent()
                .unwrap_or_else(|| std::path::Path::new("/var/lib/freeswitch-teams"))
                .join(DTMF_NUMBERS_FILE);
            if tokio::fs::read_to_string(&file).await.ok().as_deref() != Some(regex.as_str()) {
                if let Err(e) = tokio::fs::write(&file, &regex).await {
                    tracing::warn!("{}: {e}", file.display());
                }
            }
            let _ = crate::esl::api(
                &cfg.esl_addr,
                &cfg.esl_password,
                &format!("global_setvar recording_dtmf_numbers={regex}"),
            )
            .await;
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(normalize_number("tel:+41 44 555 01 61"), "+41445550161");
        assert_eq!(normalize_number("+41445550161;ext=12"), "+41445550161");
        assert_eq!(normalize_number("abc"), "");
        assert_eq!(numbers_regex(&[]), "(?!)");
        assert_eq!(
            numbers_regex(&["+41445550161".into(), "41445550162".into()]),
            "^\\+?(?:41445550161|41445550162)$"
        );
    }
}
