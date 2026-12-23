//! Anrufverlauf: speichert die Metadaten beendeter Gespräche (kein Ton, keine Inhalte).
//!
//! Hört über den Event Socket auf CHANNEL_HANGUP_COMPLETE und schreibt pro Gespräch
//! eine JSON-Zeile in `<dir>/JJJJ-MM-TT.jsonl` (UTC). Dateien älter als die
//! Aufbewahrungsdauer (höchstens 30 Tage) werden täglich gelöscht.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use tokio::{fs, io::AsyncWriteExt, sync::Mutex};

use crate::{config::Config, esl::Connection};

pub const MAX_RETENTION_DAYS: u32 = 30;
/// Höchstzahl Einträge pro Abfrage
const MAX_ROWS: usize = 5000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Record {
    /// Beginn (Unix-Sekunden)
    pub start: i64,
    /// Angenommen (Unix-Sekunden, 0 = nicht angenommen)
    pub answer: i64,
    /// Ende (Unix-Sekunden)
    pub end: i64,
    /// Gesprächsdauer ab Annahme in Sekunden
    pub billsec: i64,
    /// provider-teams | teams-provider | refer | other
    pub direction: String,
    pub from: String,
    pub to: String,
    /// FreeSWITCH Hangup-Cause der Gegenseite bzw. des Gesprächs
    pub cause: String,
    /// SIP-Status beim Beenden, falls bekannt
    pub sip_status: String,
    pub codec: String,
    /// SIP Call-ID der eingehenden Seite (für Rückfragen beim Provider oder bei Microsoft)
    pub call_id: String,
    /// UUID der A-Seite in FreeSWITCH (verknüpft Verlauf und Aufnahme)
    #[serde(default)]
    pub uuid: String,
    /// Gespräch wurde aufgezeichnet
    #[serde(default)]
    pub recorded: bool,
    /// Ton-Problem während des Gesprächs (leer = keines festgestellt)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audio: String,
    /// Vom Missbrauchsschutz abgewiesen: premium, prefix, country, limit_total, limit_user,
    /// unknown_destination (leer = nicht gesperrt)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub blocked: String,
    /// Wie das Gespräch auf der A-Seite endete (recv_bye, send_bye, recv_cancel, …)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hangup_by: String,
    /// Eingehende Seite
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<Leg>,
    /// Ausgehende Seite (fehlt, wenn das Gespräch nicht weitergeleitet wurde)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<Leg>,
}

pub struct CdrStore {
    dir: PathBuf,
    retention_days: u32,
    write_lock: Mutex<()>,
    /// Beendete A-Seiten, die noch kurz auf die Angaben der B-Seite warten
    pending: Mutex<Vec<(Record, std::time::Instant)>>,
    /// Angaben beendeter B-Seiten (UUID der A-Seite -> Seite)
    b_legs: Mutex<HashMap<String, (Leg, std::time::Instant)>>,
}

/// Wie lange eine A-Seite auf die B-Seite wartet, bevor sie gespeichert wird
const MERGE_WAIT: Duration = Duration::from_secs(3);

/// Angaben zu einer Gesprächsseite (Provider oder Teams)
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Leg {
    /// provider | teams
    pub side: String,
    /// IP-Adresse der Gegenstelle (SIP)
    pub ip: String,
    /// User-Agent bzw. Server-Header der Gegenstelle
    pub user_agent: String,
    /// Verwendetes Gateway (z. B. msteams2)
    pub gateway: String,
    pub call_id: String,
    pub codec_in: String,
    pub codec_out: String,
    pub srtp: bool,
    pub rx_packets: u64,
    pub tx_packets: u64,
    /// Fehlende oder verspätete Pakete (Empfang)
    pub rx_flaws: u64,
    /// MOS des empfangenen Tons (1–4,5; 0 = unbekannt)
    pub mos: f64,
}

impl CdrStore {
    pub fn new(cfg: &Config) -> Arc<Self> {
        Arc::new(Self {
            dir: cfg.cdr_dir.clone(),
            retention_days: cfg.cdr_retention_days.min(MAX_RETENTION_DAYS),
            write_lock: Mutex::new(()),
            pending: Mutex::new(Vec::new()),
            b_legs: Mutex::new(HashMap::new()),
        })
    }

    pub fn enabled(&self) -> bool {
        self.retention_days > 0
    }

    pub fn retention_days(&self) -> u32 {
        self.retention_days
    }

    /// Warnung, wenn in der letzten Stunde mehr Anrufe ins Ausland gingen als
    /// FRAUD_ALERT_PER_HOUR erlaubt. Liefert `null`, wenn alles normal ist.
    pub async fn fraud_alert(&self, settings_file: &Path) -> Option<serde_json::Value> {
        let eff = crate::settings::effective(settings_file);
        let get = |k: &str| eff.get(k).map(|(v, _)| v.clone()).unwrap_or_default();
        let limit: usize = get("FRAUD_ALERT_PER_HOUR").parse().unwrap_or(0);
        if limit == 0 || !self.enabled() {
            return None;
        }
        let home = format!("+{}", get("DEFAULT_COUNTRY_CODE"));
        let now = Utc::now();
        let count = self
            .query(1, now)
            .await
            .iter()
            .filter(|r| r.start >= now.timestamp() - 3600)
            .filter(|r| is_foreign_outbound(r, &home))
            .count();
        (count > limit).then(|| serde_json::json!({ "count": count, "limit": limit }))
    }

    /// Warnung, wenn in der letzten Stunde mehr Anrufe vom Missbrauchsschutz abgewiesen
    /// wurden als ABUSE_ALERT_PER_HOUR erlaubt. Liefert `null`, wenn alles normal ist.
    pub async fn abuse_alert(&self, settings_file: &Path) -> Option<serde_json::Value> {
        let eff = crate::settings::effective(settings_file);
        let limit: usize = eff
            .get("ABUSE_ALERT_PER_HOUR")
            .and_then(|(v, _)| v.parse().ok())
            .unwrap_or(0);
        if limit == 0 || !self.enabled() {
            return None;
        }
        let now = Utc::now();
        let records = self.query(1, now).await;
        blocked_summary(&records, now.timestamp(), limit)
    }

    pub fn spawn(self: &Arc<Self>, cfg: Config, media: Arc<crate::media::MediaMonitor>) {
        if !self.enabled() {
            tracing::info!("Anrufverlauf ist ausgeschaltet (CDR_RETENTION_DAYS=0)");
            return;
        }
        tracing::info!(
            "Anrufverlauf: Metadaten werden {} Tage aufbewahrt",
            self.retention_days
        );
        // Aufräumen beim Start und danach täglich
        let store = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if let Err(e) = store.prune(Utc::now()).await {
                    tracing::warn!("Anrufverlauf aufräumen: {e}");
                }
                tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
            }
        });
        // Warnungen bei Missbrauchsverdacht prüft alert.rs
        // Gesprächseinträge mit den Angaben der B-Seite zusammenführen und speichern
        let store = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                store.flush(false).await;
            }
        });
        // Ereignisse von FreeSWITCH
        let store = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if let Err(e) = store.listen(&cfg, &media).await {
                    tracing::warn!("Anrufverlauf, Verbindung zu FreeSWITCH: {e}");
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
    }

    async fn listen(
        &self,
        cfg: &Config,
        media: &crate::media::MediaMonitor,
    ) -> Result<(), crate::esl::EslError> {
        let mut conn = Connection::connect(&cfg.esl_addr, &cfg.esl_password).await?;
        conn.send("event plain CHANNEL_HANGUP_COMPLETE").await?;
        loop {
            let msg = conn.read_message().await?;
            if msg.content_type() != "text/event-plain" {
                continue;
            }
            let ev = parse_event(&msg.body);
            if let Some(mut rec) = record_from_event(&ev) {
                rec.audio = media.take_issue(&rec.uuid).await;
                self.pending
                    .lock()
                    .await
                    .push((rec, std::time::Instant::now()));
            } else if let Some((a_uuid, leg)) = b_leg_from_event(&ev) {
                let mut b = self.b_legs.lock().await;
                b.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(120));
                b.insert(a_uuid, (leg, std::time::Instant::now()));
            }
        }
    }

    /// Wartende Einträge speichern (alle bei `all`, sonst nur die genug alten)
    async fn flush(&self, all: bool) {
        let ready: Vec<Record> = {
            let mut p = self.pending.lock().await;
            let (ready, wait): (Vec<_>, Vec<_>) = p
                .drain(..)
                .partition(|(_, t)| all || t.elapsed() >= MERGE_WAIT);
            *p = wait;
            ready.into_iter().map(|(r, _)| r).collect()
        };
        for mut rec in ready {
            if let Some((leg, _)) = self.b_legs.lock().await.remove(&rec.uuid) {
                rec.b = Some(leg);
            }
            if let Err(e) = self.append(&rec).await {
                tracing::warn!("Anrufverlauf schreiben: {e}");
            }
        }
    }

    fn file_for(&self, day: NaiveDate) -> PathBuf {
        self.dir.join(format!("{}.jsonl", day.format("%Y-%m-%d")))
    }

    async fn append(&self, rec: &Record) -> std::io::Result<()> {
        let day = DateTime::from_timestamp(rec.end.max(rec.start), 0)
            .unwrap_or_else(Utc::now)
            .date_naive();
        let mut line = serde_json::to_string(rec).map_err(std::io::Error::other)?;
        line.push('\n');
        let _guard = self.write_lock.lock().await;
        fs::create_dir_all(&self.dir).await?;
        let path = self.file_for(day);
        let mut opts = fs::OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts.open(&path).await?;
        f.write_all(line.as_bytes()).await?;
        // tokio schreibt im Hintergrund: erst flush stellt sicher, dass die Zeile in der Datei steht
        f.flush().await?;
        Ok(())
    }

    /// Löscht Tagesdateien, die älter als die Aufbewahrungsdauer sind.
    async fn prune(&self, now: DateTime<Utc>) -> std::io::Result<()> {
        let Ok(mut rd) = fs::read_dir(&self.dir).await else {
            return Ok(());
        };
        let oldest = now.date_naive() - chrono::Days::new(u64::from(self.retention_days));
        while let Some(entry) = rd.next_entry().await? {
            let name = entry.file_name();
            let Some(day) = day_of_file(&name.to_string_lossy()) else {
                continue;
            };
            if day < oldest {
                fs::remove_file(entry.path()).await?;
                tracing::info!("Anrufverlauf: {} gelöscht", day.format("%d.%m.%Y"));
            }
        }
        Ok(())
    }

    /// Eintrag zu einer FreeSWITCH-UUID (für die Metadaten einer Aufnahme).
    pub async fn find(&self, uuid: &str) -> Option<Record> {
        if uuid.is_empty() || !self.enabled() {
            return None;
        }
        self.query(2, Utc::now())
            .await
            .into_iter()
            .find(|r| r.uuid == uuid)
    }

    /// Einträge der letzten `days` Tage, neueste zuerst.
    pub async fn query(&self, days: u32, now: DateTime<Utc>) -> Vec<Record> {
        let days = days.clamp(1, self.retention_days.max(1));
        let mut out = Vec::new();
        let since = now.timestamp() - i64::from(days) * 86_400;
        for i in 0..=days {
            let day = now.date_naive() - chrono::Days::new(u64::from(i));
            out.extend(read_file(&self.file_for(day)).await);
        }
        out.retain(|r| r.start >= since);
        out.sort_by_key(|r| std::cmp::Reverse(r.start));
        out.truncate(MAX_ROWS);
        out
    }
}

/// Zählt die abgewiesenen Anrufe der letzten Stunde nach Grund; `None` bis zur Grenze.
pub fn blocked_summary(records: &[Record], now: i64, limit: usize) -> Option<serde_json::Value> {
    let recent: Vec<&Record> = records
        .iter()
        .filter(|r| r.start >= now - 3600 && !r.blocked.is_empty())
        .collect();
    if recent.len() <= limit {
        return None;
    }
    let mut kinds: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let mut sources: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for r in &recent {
        *kinds.entry(r.blocked.as_str()).or_default() += 1;
        *sources.entry(r.from.as_str()).or_default() += 1;
    }
    // Häufigste Absender zuerst (höchstens fünf)
    let mut top: Vec<(&str, usize)> = sources.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    top.truncate(5);
    Some(serde_json::json!({
        "count": recent.len(),
        "limit": limit,
        "kinds": kinds,
        "top": top.iter().map(|(f, n)| serde_json::json!({ "from": f, "count": n })).collect::<Vec<_>>(),
    }))
}

/// Anruf aus Teams an eine ausländische Nummer (E.164 ohne die eigene Ländervorwahl).
fn is_foreign_outbound(r: &Record, home_prefix: &str) -> bool {
    let to = if let Some(rest) = r.to.strip_prefix("00") {
        format!("+{rest}")
    } else {
        r.to.clone()
    };
    r.direction == "teams-provider" && to.starts_with('+') && !to.starts_with(home_prefix)
}

fn day_of_file(name: &str) -> Option<NaiveDate> {
    let stem = name.strip_suffix(".jsonl")?;
    NaiveDate::parse_from_str(stem, "%Y-%m-%d").ok()
}

async fn read_file(path: &Path) -> Vec<Record> {
    let Ok(text) = fs::read_to_string(path).await else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| serde_json::from_str::<Record>(l).ok())
        .collect()
}

/// Zerlegt ein «text/event-plain»-Ereignis (Werte sind URL-kodiert).
pub fn parse_event(body: &str) -> HashMap<String, String> {
    body.lines()
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_string(), url_decode(v)))
        .collect()
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                Ok(b) => {
                    out.push(b);
                    i += 3;
                }
                Err(_) => {
                    out.push(b'%');
                    i += 1;
                }
            },
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Nur die A-Seite eines Gesprächs (Call-Direction «inbound») wird gespeichert,
/// sonst stünde jedes Gespräch doppelt im Verlauf.
pub fn record_from_event(ev: &HashMap<String, String>) -> Option<Record> {
    let g = |k: &str| ev.get(k).map(String::as_str).unwrap_or("");
    if g("Event-Name") != "CHANNEL_HANGUP_COMPLETE" || g("Call-Direction") != "inbound" {
        return None;
    }
    let num = |k: &str| g(k).parse::<i64>().unwrap_or(0);
    let context = g("Caller-Context");
    let direction = match context {
        "from-provider" => "provider-teams",
        "from-teams" => "teams-provider",
        "refer" => "refer",
        _ => "other",
    };
    let first = |keys: &[&str]| {
        keys.iter()
            .map(|k| g(k))
            .find(|v| !v.is_empty())
            .unwrap_or("")
            .to_string()
    };
    let from = first(&[
        "variable_effective_caller_id_number",
        "Caller-Caller-ID-Number",
    ]);
    let to = first(&[
        "variable_teams_dest",
        "variable_provider_dest",
        "variable_sbc_blocked_to",
        "Caller-Destination-Number",
    ]);
    // Ursache der Gegenseite ist aussagekräftiger (z. B. USER_BUSY statt NORMAL_CLEARING)
    let cause = first(&[
        "variable_last_bridge_hangup_cause",
        "variable_originate_disposition",
        "Hangup-Cause",
    ]);
    Some(Record {
        start: num("variable_start_epoch"),
        answer: num("variable_answer_epoch"),
        end: num("variable_end_epoch"),
        billsec: num("variable_billsec"),
        direction: direction.into(),
        from,
        to,
        cause,
        sip_status: g("variable_sip_term_status").to_string(),
        codec: first(&["variable_read_codec", "Channel-Read-Codec-Name"]),
        call_id: g("variable_sip_call_id").to_string(),
        uuid: g("Unique-ID").to_string(),
        recorded: g("variable_sbc_record") == "true",
        audio: String::new(),
        blocked: g("variable_sbc_blocked").to_string(),
        hangup_by: g("variable_sip_hangup_disposition").to_string(),
        a: Some(leg_from_event(ev)),
        b: None,
    })
}

/// Angaben einer Gesprächsseite aus CHANNEL_HANGUP_COMPLETE
pub fn leg_from_event(ev: &HashMap<String, String>) -> Leg {
    let g = |k: &str| ev.get(k).map(String::as_str).unwrap_or("");
    let n = |k: &str| g(k).parse::<f64>().unwrap_or(0.0);
    let profile = g("variable_sofia_profile_name");
    let side = match profile {
        "teams" | "provider" => profile.to_string(),
        _ => crate::media::side_of(g("Channel-Name")).to_string(),
    };
    Leg {
        side,
        ip: [g("variable_sip_network_ip"), g("variable_sip_reply_host")]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or("")
            .to_string(),
        user_agent: g("variable_sip_user_agent").chars().take(120).collect(),
        gateway: g("variable_sip_gateway_name").to_string(),
        call_id: g("variable_sip_call_id").to_string(),
        codec_in: g("variable_read_codec").to_string(),
        codec_out: g("variable_write_codec").to_string(),
        srtp: g("variable_rtp_secure_media_confirmed") == "true"
            || g("variable_rtp_secure_media_confirmed_audio") == "true"
            || !g("variable_rtp_has_crypto").is_empty(),
        rx_packets: n("variable_rtp_audio_in_packet_count") as u64,
        tx_packets: n("variable_rtp_audio_out_packet_count") as u64,
        rx_flaws: n("variable_rtp_audio_in_flaw_total") as u64,
        mos: n("variable_rtp_audio_in_mos"),
    }
}

/// B-Seite eines weitergeleiteten Gesprächs (ausgehender Kanal, von der A-Seite erzeugt)
pub fn b_leg_from_event(ev: &HashMap<String, String>) -> Option<(String, Leg)> {
    let g = |k: &str| ev.get(k).map(String::as_str).unwrap_or("");
    if g("Event-Name") != "CHANNEL_HANGUP_COMPLETE" || g("Call-Direction") != "outbound" {
        return None;
    }
    let a = [g("variable_originator"), g("Other-Leg-Unique-ID")]
        .into_iter()
        .find(|v| !v.is_empty())?;
    Some((a.to_string(), leg_from_event(ev)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn decodes_event_plain() {
        let body = "Event-Name: CHANNEL_HANGUP_COMPLETE\nCaller-Caller-ID-Number: %2B41791234567\nCaller-Caller-ID-Name: Anna%20Muster\n";
        let e = parse_event(body);
        assert_eq!(e["Caller-Caller-ID-Number"], "+41791234567");
        assert_eq!(e["Caller-Caller-ID-Name"], "Anna Muster");
        assert_eq!(url_decode("50%"), "50%");
        assert_eq!(url_decode("%zz"), "%zz");
    }

    #[test]
    fn only_a_leg_is_recorded() {
        let b_leg = ev(&[
            ("Event-Name", "CHANNEL_HANGUP_COMPLETE"),
            ("Call-Direction", "outbound"),
        ]);
        assert!(record_from_event(&b_leg).is_none());
    }

    #[test]
    fn builds_record_from_provider_call() {
        let a = ev(&[
            ("Event-Name", "CHANNEL_HANGUP_COMPLETE"),
            ("Call-Direction", "inbound"),
            ("Caller-Context", "from-provider"),
            ("Caller-Caller-ID-Number", "0791234567"),
            ("variable_effective_caller_id_number", "+41791234567"),
            ("Caller-Destination-Number", "+41441234560"),
            ("variable_teams_dest", "+41441234560"),
            ("variable_start_epoch", "1797590000"),
            ("variable_answer_epoch", "1797590009"),
            ("variable_end_epoch", "1797590060"),
            ("variable_billsec", "51"),
            ("Hangup-Cause", "NORMAL_CLEARING"),
            ("variable_read_codec", "PCMA"),
            ("variable_sip_call_id", "abc@203.0.113.1"),
        ]);
        let r = record_from_event(&a).expect("Eintrag");
        assert_eq!(r.direction, "provider-teams");
        assert_eq!(r.from, "+41791234567");
        assert_eq!(r.to, "+41441234560");
        assert_eq!(r.billsec, 51);
        assert_eq!(r.cause, "NORMAL_CLEARING");
        assert_eq!(r.codec, "PCMA");
    }

    #[test]
    fn foreign_outbound() {
        let mut r = Record {
            start: 0,
            answer: 0,
            end: 0,
            billsec: 0,
            direction: "teams-provider".into(),
            from: "+41445550161".into(),
            to: "+4930123456".into(),
            cause: String::new(),
            sip_status: String::new(),
            codec: String::new(),
            call_id: String::new(),
            uuid: String::new(),
            recorded: false,
            audio: String::new(),
            blocked: String::new(),
            hangup_by: String::new(),
            a: None,
            b: None,
        };
        assert!(is_foreign_outbound(&r, "+41"));
        r.to = "0049301234".into();
        assert!(is_foreign_outbound(&r, "+41"));
        r.to = "+41791234567".into();
        assert!(!is_foreign_outbound(&r, "+41"));
        r.to = "+4930123456".into();
        r.direction = "provider-teams".into();
        assert!(!is_foreign_outbound(&r, "+41"));
    }

    #[test]
    fn blocked_calls_are_counted() {
        let ev = ev(&[
            ("Event-Name", "CHANNEL_HANGUP_COMPLETE"),
            ("Call-Direction", "inbound"),
            ("Caller-Context", "from-teams"),
            ("Caller-Caller-ID-Number", "+41445550161"),
            ("Caller-Destination-Number", "sbc-blocked-limit-user"),
            ("variable_sbc_blocked", "limit_user"),
            ("variable_sbc_blocked_to", "+4930123456"),
            ("variable_start_epoch", "1000"),
        ]);
        let r = record_from_event(&ev).unwrap();
        assert_eq!(r.blocked, "limit_user");
        assert_eq!(
            r.to, "+4930123456",
            "Ziel vor der Weiterleitung, nicht das interne Ziel"
        );
        assert_eq!(r.direction, "teams-provider");

        let mk = |start: i64, blocked: &str, from: &str| Record {
            start,
            from: from.into(),
            blocked: blocked.into(),
            ..Record::default()
        };
        let now = 10_000;
        let rows = vec![
            mk(now - 60, "country", "+41445550161"),
            mk(now - 120, "country", "+41445550161"),
            mk(now - 180, "premium", "+41445550162"),
            mk(now - 240, "", "+41445550163"),
            mk(now - 7200, "country", "+41445550164"),
        ];
        assert!(
            blocked_summary(&rows, now, 3).is_none(),
            "drei sind nicht mehr als drei"
        );
        let a = blocked_summary(&rows, now, 2).unwrap();
        assert_eq!(a["count"], 3);
        assert_eq!(a["kinds"]["country"], 2);
        assert_eq!(a["top"][0]["from"], "+41445550161");
        assert_eq!(a["top"][0]["count"], 2);
    }

    #[tokio::test]
    async fn append_query_and_prune() {
        let dir = std::env::temp_dir().join(format!("cdr-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir).await;
        let store = CdrStore {
            dir: dir.clone(),
            retention_days: 30,
            write_lock: Mutex::new(()),
            pending: Mutex::new(Vec::new()),
            b_legs: Mutex::new(HashMap::new()),
        };
        let now = Utc::now();
        let mk = |start: i64| Record {
            start,
            answer: start,
            end: start + 10,
            billsec: 10,
            direction: "teams-provider".into(),
            from: "+41441234560".into(),
            to: "+41791234567".into(),
            cause: "NORMAL_CLEARING".into(),
            sip_status: "200".into(),
            codec: "PCMA".into(),
            call_id: String::new(),
            uuid: String::new(),
            recorded: false,
            audio: String::new(),
            blocked: String::new(),
            hangup_by: String::new(),
            a: None,
            b: None,
        };
        let recent = mk(now.timestamp() - 3600);
        let old = mk(now.timestamp() - 40 * 86_400);
        store.append(&recent).await.unwrap();
        store.append(&old).await.unwrap();

        let rows = store.query(30, now).await;
        assert_eq!(rows, vec![recent.clone()]);

        store.prune(now).await.unwrap();
        let mut left = 0;
        let mut rd = fs::read_dir(&dir).await.unwrap();
        while rd.next_entry().await.unwrap().is_some() {
            left += 1;
        }
        assert_eq!(left, 1, "nur die Datei von heute bleibt");
        let _ = fs::remove_dir_all(&dir).await;
    }

    #[tokio::test]
    async fn merges_b_leg() {
        let dir = std::env::temp_dir().join(format!(
            "cdr-merge-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir).await;
        let store = CdrStore {
            dir: dir.clone(),
            retention_days: 30,
            write_lock: Mutex::new(()),
            pending: Mutex::new(Vec::new()),
            b_legs: Mutex::new(HashMap::new()),
        };
        let a: HashMap<String, String> = [
            ("Event-Name", "CHANNEL_HANGUP_COMPLETE"),
            ("Call-Direction", "inbound"),
            ("Unique-ID", "aaa"),
            ("Caller-Context", "from-provider"),
            ("variable_sofia_profile_name", "provider"),
            ("variable_sip_hangup_disposition", "recv_bye"),
            ("variable_rtp_audio_in_packet_count", "500"),
            ("variable_rtp_audio_in_mos", "4.40"),
            ("variable_start_epoch", &Utc::now().timestamp().to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let b: HashMap<String, String> = [
            ("Event-Name", "CHANNEL_HANGUP_COMPLETE"),
            ("Call-Direction", "outbound"),
            ("variable_originator", "aaa"),
            ("variable_sofia_profile_name", "teams"),
            ("variable_sip_gateway_name", "msteams2"),
            ("variable_rtp_secure_media_confirmed", "true"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        assert!(b_leg_from_event(&a).is_none());
        let rec = record_from_event(&a).unwrap();
        assert_eq!(rec.hangup_by, "recv_bye");
        let al = rec.a.clone().unwrap();
        assert_eq!(
            (al.side.as_str(), al.rx_packets, al.mos),
            ("provider", 500, 4.4)
        );
        store
            .pending
            .lock()
            .await
            .push((rec, std::time::Instant::now()));
        let (k, leg) = b_leg_from_event(&b).unwrap();
        store
            .b_legs
            .lock()
            .await
            .insert(k, (leg, std::time::Instant::now()));
        store.flush(true).await;
        let got = store.query(1, Utc::now()).await;
        assert_eq!(got.len(), 1, "{got:?}");
        let bl = got[0].b.clone().unwrap();
        assert_eq!(
            (bl.side.as_str(), bl.gateway.as_str(), bl.srtp),
            ("teams", "msteams2", true)
        );
        let _ = fs::remove_dir_all(&dir).await;
    }
}
