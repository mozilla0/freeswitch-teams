//! HTTP-API für die Weboberfläche.

use std::{collections::BTreeMap, convert::Infallible, sync::Arc, time::Duration};

use axum::{
    extract::{Path, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    Json,
};
use futures_util::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio_stream::wrappers::BroadcastStream;

use crate::{auth, config::Config, esl, logs::LogHub, settings};

pub struct AppState {
    pub cfg: Config,
    pub logs: Arc<LogHub>,
    pub login_lock: Mutex<()>,
    /// Laufzeit von FreeSWITCH (Sekunden) beim Anfordern eines Neustarts «elegant».
    /// FreeSWITCH meldet einen vorgemerkten Neustart nicht selbst, darum merkt sich die GUI ihn.
    pub shutdown_requested: Mutex<Option<u64>>,
}

pub type Shared = Arc<AppState>;

// ---------------------------------------------------------------------------
// Fehler
// ---------------------------------------------------------------------------

pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<esl::EslError> for ApiError {
    fn from(e: esl::EslError) -> Self {
        ApiError(StatusCode::BAD_GATEWAY, e.to_string())
    }
}

fn bad_request(msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, msg.into())
}

type ApiResult<T> = Result<T, ApiError>;

// ---------------------------------------------------------------------------
// Middleware
// ---------------------------------------------------------------------------

/// Sicherheits-Header für alle Antworten.
pub async fn security_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
             connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ),
    );
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Prüft die Sitzung für /api/* (ausser Login) und verlangt bei schreibenden
/// Anfragen den Header X-Requested-With (Schutz gegen CSRF, zusätzlich zu SameSite=Strict).
pub async fn require_auth(State(state): State<Shared>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    // In verschachtelten Routern ist das Präfix /api bereits entfernt
    if path == "/login" || path == "/api/login" {
        return next.run(req).await;
    }
    if req.method() != Method::GET && req.headers().get("x-requested-with").map(|v| v != "sbc-gui").unwrap_or(true) {
        return ApiError(StatusCode::FORBIDDEN, "Ungültige Anfrage".into()).into_response();
    }
    let user = req
        .headers()
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|c| auth::cookie_value(c, auth::COOKIE_NAME))
        .and_then(|t| auth::verify_token(&state.cfg.session_secret, &t));
    match user {
        Some(u) if auth::constant_eq(&u, &state.cfg.user) => next.run(req).await,
        _ => ApiError(StatusCode::UNAUTHORIZED, "Nicht angemeldet".into()).into_response(),
    }
}

// ---------------------------------------------------------------------------
// Anmeldung
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct LoginRequest {
    username: String,
    password: String,
}

fn session_cookie(cfg: &Config, value: &str, max_age: i64) -> HeaderValue {
    let secure = if cfg.cookie_secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}",
        auth::COOKIE_NAME
    ))
    .expect("gültiger Cookie-Header")
}

pub async fn login(State(state): State<Shared>, headers: HeaderMap, Json(body): Json<LoginRequest>) -> Response {
    if headers.get("x-requested-with").map(|v| v != "sbc-gui").unwrap_or(true) {
        return ApiError(StatusCode::FORBIDDEN, "Ungültige Anfrage".into()).into_response();
    }
    // Versuche nacheinander abarbeiten und Fehlversuche bremsen
    let _guard = state.login_lock.lock().await;
    let cfg = &state.cfg;
    let hash = cfg.password_hash.clone();
    let password = body.password.clone();
    let pw_ok = tokio::task::spawn_blocking(move || auth::verify_password(&hash, &password))
        .await
        .unwrap_or(false);
    let ok = auth::constant_eq(&body.username, &cfg.user) & pw_ok;
    if !ok {
        tracing::warn!("Fehlgeschlagene Anmeldung für «{}»", body.username);
        tokio::time::sleep(Duration::from_secs(2)).await;
        return ApiError(StatusCode::UNAUTHORIZED, "Benutzername oder Passwort falsch".into()).into_response();
    }
    let token = auth::make_token(&cfg.session_secret, &cfg.user, cfg.session_hours);
    let mut res = Json(json!({ "user": cfg.user })).into_response();
    res.headers_mut()
        .insert(header::SET_COOKIE, session_cookie(cfg, &token, cfg.session_hours * 3600));
    res
}

pub async fn logout(State(state): State<Shared>) -> Response {
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut().insert(header::SET_COOKIE, session_cookie(&state.cfg, "", 0));
    res
}

pub async fn me(State(state): State<Shared>) -> Json<Value> {
    Json(json!({ "user": state.cfg.user, "sbc_fqdn": state.cfg.sbc_fqdn }))
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct Profile {
    name: String,
    data: String,
    state: String,
}

#[derive(Deserialize, Default)]
struct GatewayList {
    #[serde(rename = "gateway", default)]
    gateways: Vec<GatewayXml>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct GatewayXml {
    name: String,
    profile: String,
    proxy: String,
    state: String,
    status: String,
    pingtime: String,
    #[serde(rename = "uptime-usec")]
    uptime_usec: String,
    #[serde(rename = "calls-in")]
    calls_in: String,
    #[serde(rename = "calls-out")]
    calls_out: String,
    #[serde(rename = "failed-calls-in")]
    failed_calls_in: String,
    #[serde(rename = "failed-calls-out")]
    failed_calls_out: String,
}

#[derive(Serialize)]
struct Gateway {
    name: String,
    profile: String,
    proxy: String,
    state: String,
    status: String,
    ping_ms: Option<f64>,
    uptime_sec: u64,
    calls_in: u64,
    calls_out: u64,
    failed_in: u64,
    failed_out: u64,
}

/// Profile aus «sofia status»; ein Profil mit UDP/TCP und TLS erscheint dort zweimal
/// und wird zu einer Zeile zusammengefasst.
fn parse_profiles(text: &str) -> Vec<Profile> {
    let mut out: Vec<Profile> = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split('\t').map(str::trim).collect();
        if cols.len() != 4 || cols[1] != "profile" {
            continue;
        }
        if let Some(p) = out.iter_mut().find(|p| p.name == cols[0]) {
            p.data.push_str(" · ");
            p.data.push_str(cols[2]);
            if !cols[3].starts_with("RUNNING") {
                p.state = cols[3].to_string();
            }
        } else {
            out.push(Profile { name: cols[0].to_string(), data: cols[2].to_string(), state: cols[3].to_string() });
        }
    }
    out
}

fn parse_gateways(xml: &str) -> Vec<Gateway> {
    // Die XML-Deklaration (ISO-8859-1) entfernen, Inhalt ist ASCII
    let body = xml.find("<gateways").map(|i| &xml[i..]).unwrap_or("");
    let list: GatewayList = quick_xml::de::from_str(body).unwrap_or_default();
    list.gateways
        .into_iter()
        .map(|g| Gateway {
            ping_ms: g.pingtime.parse::<f64>().ok().filter(|v| *v > 0.0),
            uptime_sec: g.uptime_usec.parse::<u64>().unwrap_or(0) / 1_000_000,
            calls_in: g.calls_in.parse().unwrap_or(0),
            calls_out: g.calls_out.parse().unwrap_or(0),
            failed_in: g.failed_calls_in.parse().unwrap_or(0),
            failed_out: g.failed_calls_out.parse().unwrap_or(0),
            name: g.name,
            profile: g.profile,
            proxy: g.proxy,
            state: g.state,
            status: g.status,
        })
        .collect()
}

/// Liest «N session(s) - peak P» und «M session(s) max» aus der Ausgabe von «status».
fn parse_sessions(status: &str) -> (u64, u64, u64) {
    let mut active = 0;
    let mut peak = 0;
    let mut max = 0;
    for line in status.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() >= 5 && words[1] == "session(s)" && words[2] == "-" && words[3] == "peak" {
            active = words[0].parse().unwrap_or(0);
            peak = words[4].trim_end_matches(',').parse().unwrap_or(0);
        } else if words.len() == 3 && words[1] == "session(s)" && words[2] == "max" {
            max = words[0].parse().unwrap_or(0);
        }
    }
    (active, peak, max)
}

#[derive(Deserialize, Serialize)]
struct CertInfo {
    subject: String,
    issuer: String,
    not_after: String,
}

fn cert_info(cfg: &Config) -> Option<Value> {
    let raw = std::fs::read_to_string(&cfg.cert_info_file).ok()?;
    let info: CertInfo = serde_json::from_str(raw.trim()).ok()?;
    // Format von openssl -dateopt iso_8601: «2027-01-17 09:12:48Z»
    let days_left = chrono::NaiveDateTime::parse_from_str(info.not_after.trim_end_matches('Z'), "%Y-%m-%d %H:%M:%S")
        .ok()
        .map(|dt| (dt.and_utc() - chrono::Utc::now()).num_days());
    Some(json!({
        "subject": info.subject,
        "issuer": info.issuer,
        "not_after": info.not_after,
        "days_left": days_left,
    }))
}

fn settings_pending(cfg: &Config, uptime_sec: u64) -> bool {
    let Ok(meta) = std::fs::metadata(&cfg.settings_file) else { return false };
    let Ok(modified) = meta.modified() else { return false };
    let started = std::time::SystemTime::now() - Duration::from_secs(uptime_sec);
    modified > started
}

pub async fn status(State(state): State<Shared>) -> ApiResult<Json<Value>> {
    let cfg = &state.cfg;
    let out = esl::api_many(
        &cfg.esl_addr,
        &cfg.esl_password,
        &["version short", "uptime", "status", "sofia status", "sofia xmlstatus gateway"],
    )
    .await?;
    let uptime_sec = out[1].trim().parse::<u64>().unwrap_or(0);
    let (active, peak, max) = parse_sessions(&out[2]);
    let shutdown_pending = {
        let mut req = state.shutdown_requested.lock().await;
        match *req {
            // Gleicher Prozess (Laufzeit nicht zurückgesetzt) = Neustart steht noch aus
            Some(at) if uptime_sec >= at => true,
            Some(_) => {
                *req = None;
                false
            }
            None => false,
        }
    };
    Ok(Json(json!({
        "version": out[0].trim(),
        "uptime_sec": uptime_sec,
        "sessions": { "active": active, "peak": peak, "max": max },
        "shutdown_pending": shutdown_pending,
        "profiles": parse_profiles(&out[3]),
        "gateways": parse_gateways(&out[4]),
        "cert": cert_info(cfg),
        "settings_pending": settings_pending(cfg, uptime_sec),
        "sbc_fqdn": cfg.sbc_fqdn,
    })))
}

// ---------------------------------------------------------------------------
// Gespräche
// ---------------------------------------------------------------------------

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

pub async fn calls(State(state): State<Shared>) -> ApiResult<Json<Value>> {
    let cfg = &state.cfg;
    let raw = esl::api(&cfg.esl_addr, &cfg.esl_password, "show calls as json").await?;
    let parsed: Value = serde_json::from_str(raw.trim()).unwrap_or(json!({}));
    let rows = parsed.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let calls: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "uuid": s(r, "uuid"),
                "created_epoch": s(r, "created_epoch").parse::<i64>().unwrap_or(0),
                "direction": s(r, "direction"),
                "a_channel": s(r, "name"),
                "b_channel": s(r, "b_name"),
                "cid_num": s(r, "cid_num"),
                "dest": s(r, "dest"),
                "callstate": s(r, "callstate"),
                "a_codec": s(r, "read_codec"),
                "b_codec": s(r, "b_read_codec"),
                "a_secure": s(r, "secure"),
                "b_secure": s(r, "b_secure"),
            })
        })
        .collect();
    Ok(Json(json!({ "calls": calls })))
}

fn valid_uuid(u: &str) -> bool {
    u.len() == 36 && u.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

pub async fn hangup(State(state): State<Shared>, Path(uuid): Path<String>) -> ApiResult<Json<Value>> {
    if !valid_uuid(&uuid) {
        return Err(bad_request("Ungültige UUID"));
    }
    let cfg = &state.cfg;
    let res = esl::api(&cfg.esl_addr, &cfg.esl_password, &format!("uuid_kill {uuid} MANAGER_REQUEST")).await?;
    tracing::info!("Gespräch {uuid} beendet: {}", res.trim());
    Ok(Json(json!({ "result": res.trim() })))
}

// ---------------------------------------------------------------------------
// Aktionen
// ---------------------------------------------------------------------------

pub async fn action(State(state): State<Shared>, Path(name): Path<String>) -> ApiResult<Json<Value>> {
    let cmd = match name.as_str() {
        "reloadxml" => "reloadxml",
        "siptrace-on" => "sofia global siptrace on",
        "siptrace-off" => "sofia global siptrace off",
        "restart-teams" => "sofia profile teams restart",
        "restart-provider" => "sofia profile provider restart",
        "register-provider" => "sofia profile provider register provider",
        "cancel-shutdown" => "fsctl shutdown cancel",
        _ => return Err(bad_request("Unbekannte Aktion")),
    };
    let cfg = &state.cfg;
    let res = esl::api(&cfg.esl_addr, &cfg.esl_password, cmd).await?;
    if name == "cancel-shutdown" {
        *state.shutdown_requested.lock().await = None;
    }
    tracing::info!("Aktion {name}: {}", res.trim());
    Ok(Json(json!({ "result": res.trim() })))
}

// ---------------------------------------------------------------------------
// Log
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct LogQuery {
    limit: Option<usize>,
}

pub async fn logs(State(state): State<Shared>, Query(q): Query<LogQuery>) -> Json<Value> {
    let lines = state.logs.recent(q.limit.unwrap_or(500).min(1000)).await;
    Json(json!({ "lines": lines }))
}

pub async fn logs_stream(State(state): State<Shared>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.logs.tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|item| async move {
        match item {
            Ok(line) => Some(Ok(Event::default().data(line))),
            // Zu langsamer Client: verpasste Zeilen überspringen
            Err(_) => Some(Ok(Event::default().event("gap").data("…"))),
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

// ---------------------------------------------------------------------------
// Einstellungen
// ---------------------------------------------------------------------------

pub async fn get_settings(State(state): State<Shared>) -> Json<Value> {
    let eff = settings::effective(&state.cfg.settings_file);
    let fields: Vec<Value> = settings::FIELDS
        .iter()
        .map(|f| {
            let (value, source) = eff.get(f.key).cloned().unwrap_or_default();
            let is_password = matches!(f.kind, settings::Kind::Password);
            json!({
                "key": f.key,
                "label": f.label,
                "help": f.help,
                "kind": f.kind,
                "options": f.options,
                "group": f.group,
                "value": if is_password { String::new() } else { value.clone() },
                "is_set": !value.is_empty(),
                "source": source,
            })
        })
        .collect();
    Json(json!({ "fields": fields }))
}

#[derive(Deserialize)]
pub struct SettingsUpdate {
    values: BTreeMap<String, String>,
}

pub async fn put_settings(State(state): State<Shared>, Json(body): Json<SettingsUpdate>) -> ApiResult<Json<Value>> {
    let path = &state.cfg.settings_file;
    let mut current = settings::load_overrides(path);
    let effective = settings::effective(path);

    for (key, raw) in &body.values {
        let f = settings::field(key).ok_or_else(|| bad_request(format!("Unbekannte Einstellung: {key}")))?;
        let value = raw.trim().to_string();
        if matches!(f.kind, settings::Kind::Password) && value.is_empty() {
            continue; // leer = unverändert
        }
        settings::validate(key, &value).map_err(bad_request)?;
        // Nur speichern, wenn der Wert vom bisher wirksamen abweicht oder schon überschrieben war
        let unchanged = effective.get(key).map(|(v, _)| v == &value).unwrap_or(false);
        if unchanged && !current.contains_key(key) {
            continue;
        }
        current.insert(key.clone(), value);
    }

    settings::save(path, &current)
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("Speichern fehlgeschlagen: {e}")))?;
    tracing::info!("Einstellungen gespeichert ({} Werte überschrieben)", current.len());
    Ok(Json(json!({ "saved": current.len() })))
}

pub async fn reset_settings(State(state): State<Shared>) -> ApiResult<Json<Value>> {
    match std::fs::remove_file(&state.cfg.settings_file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
    tracing::info!("Einstellungen der Weboberfläche zurückgesetzt");
    Ok(Json(json!({ "reset": true })))
}

#[derive(Deserialize)]
pub struct ApplyRequest {
    mode: String,
}

/// Übernimmt die Einstellungen, indem FreeSWITCH beendet wird. Docker startet den
/// Container neu, und fs-prepare.sh erzeugt die Konfiguration mit den neuen Werten.
pub async fn apply(State(state): State<Shared>, Json(body): Json<ApplyRequest>) -> ApiResult<(StatusCode, Json<Value>)> {
    let cmd = match body.mode.as_str() {
        "graceful" => "fsctl shutdown elegant",
        "now" => "fsctl shutdown",
        _ => return Err(bad_request("mode muss graceful oder now sein")),
    };
    let cfg = &state.cfg;
    tracing::info!("Übernehmen der Einstellungen: {cmd}");
    if body.mode == "graceful" {
        let uptime = esl::api(&cfg.esl_addr, &cfg.esl_password, "uptime").await?;
        *state.shutdown_requested.lock().await = Some(uptime.trim().parse().unwrap_or(0));
    }
    // FreeSWITCH trennt die Verbindung beim Beenden oft vor der Antwort
    let _ = tokio::time::timeout(Duration::from_secs(3), esl::api(&cfg.esl_addr, &cfg.esl_password, cmd)).await;
    Ok((StatusCode::ACCEPTED, Json(json!({ "accepted": true }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions() {
        let text = "UP 0 years\n0 session(s) since startup\n3 session(s) - peak 7, last 5min 2 \n50 session(s) max\n";
        assert_eq!(parse_sessions(text), (3, 7, 50));
    }

    #[test]
    fn profiles() {
        let text = "  Name\tType\tData\tState\n=====\n  provider\tprofile\tsip:mod_sofia@1.2.3.4:5080\tRUNNING (0)\n  provider\tprofile\tsip:mod_sofia@1.2.3.4:5081\tRUNNING (0) (TLS)\n  provider::provider\tgateway\tsip:x@y\tREGED\n";
        let p = parse_profiles(text);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "provider");
        assert!(p[0].data.contains("5081"));
    }

    #[test]
    fn gateways() {
        let xml = r#"<?xml version="1.0" encoding="ISO-8859-1"?>
<gateways>
  <gateway>
    <name>msteams1</name><profile>teams</profile><proxy>sip:sip.pstnhub.microsoft.com:5061</proxy>
    <pingtime>12.50</pingtime><state>NOREG</state><status>UP</status>
    <uptime-usec>8289324</uptime-usec><calls-in>2</calls-in><calls-out>1</calls-out>
    <failed-calls-in>0</failed-calls-in><failed-calls-out>3</failed-calls-out>
  </gateway>
</gateways>"#;
        let g = parse_gateways(xml);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].name, "msteams1");
        assert_eq!(g[0].status, "UP");
        assert_eq!(g[0].ping_ms, Some(12.5));
        assert_eq!(g[0].uptime_sec, 8);
        assert_eq!(g[0].failed_out, 3);
    }

    #[test]
    fn uuid_check() {
        assert!(valid_uuid("6b98b087-a989-4754-9828-611fc492984b"));
        assert!(!valid_uuid("6b98b087-a989-4754-9828-611fc492984b; shutdown"));
    }
}
