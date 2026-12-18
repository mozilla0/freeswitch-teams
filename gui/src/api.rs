//! HTTP-API für die Weboberfläche.

use std::{collections::BTreeMap, convert::Infallible, sync::Arc, time::Duration};

use axum::{
    extract::{Extension, Path, Query, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Redirect, Response,
    },
    Json,
};
use futures_util::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex;
use tokio_stream::wrappers::BroadcastStream;

use crate::{
    auth,
    config::Config,
    esl,
    logs::LogHub,
    oidc::{Entra, Role},
    settings,
};

pub struct AppState {
    pub cfg: Config,
    pub logs: Arc<LogHub>,
    pub cdr: Arc<crate::cdr::CdrStore>,
    pub entra: Entra,
    /// Laufzeit von FreeSWITCH (Sekunden) beim Anfordern eines Neustarts «elegant».
    /// FreeSWITCH meldet einen vorgemerkten Neustart nicht selbst, darum merkt sich die GUI ihn.
    pub shutdown_requested: Mutex<Option<u64>>,
    /// Abgemeldete Sitzungen (Hash des Cookies -> Ablaufzeit). Sitzungen sind signierte
    /// Cookies ohne Server-Speicher; damit ein kopiertes Cookie nach dem Abmelden nicht
    /// weiter gilt, wird es hier bis zu seinem Ablauf gesperrt.
    pub revoked: Mutex<std::collections::HashMap<[u8; 32], i64>>,
}

fn token_hash(token: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(token.as_bytes()).into()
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
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000"),
    );
    if !h.contains_key(header::CACHE_CONTROL) {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn cookie(cfg: &Config, name: &str, value: &str, max_age: i64) -> HeaderValue {
    let secure = if cfg.cookie_secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .expect("gültiger Cookie-Header")
}

fn session_cookie(cfg: &Config, user: &auth::SessionUser) -> HeaderValue {
    let ttl = user.remaining(now()).max(0);
    let token = auth::make_token(&cfg.session_secret, &user.encode(), ttl);
    cookie(
        cfg,
        auth::session_cookie_name(cfg.cookie_secure),
        &token,
        ttl,
    )
}

fn session_token(state: &AppState, headers: &axum::http::HeaderMap) -> Option<String> {
    headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|c| auth::cookie_value(c, auth::session_cookie_name(state.cfg.cookie_secure)))
}

/// Angemeldeter Benutzer aus dem Sitzungs-Cookie (Signatur, Höchstdauer, Leerlauf,
/// Abmeldung geprüft).
async fn session_user(
    state: &AppState,
    headers: &axum::http::HeaderMap,
) -> Option<auth::SessionUser> {
    let token = session_token(state, headers)?;
    if state.revoked.lock().await.contains_key(&token_hash(&token)) {
        return None;
    }
    let user = auth::verify_token(&state.cfg.session_secret, &token)
        .and_then(|s| auth::SessionUser::decode(&s))?;
    (user.remaining(now()) > 0).then_some(user)
}

/// Prüft die Sitzung für /api/* und verlangt bei schreibenden Anfragen den Header
/// X-Requested-With (Schutz gegen CSRF, zusätzlich zu SameSite). Verlängert die
/// Sitzung bei Aktivität (höchstens bis 8 h nach der Anmeldung).
pub async fn require_auth(State(state): State<Shared>, mut req: Request, next: Next) -> Response {
    if req.method() != Method::GET
        && req
            .headers()
            .get("x-requested-with")
            .map(|v| v != "sbc-gui")
            .unwrap_or(true)
    {
        return ApiError(StatusCode::FORBIDDEN, "Ungültige Anfrage".into()).into_response();
    }
    let Some(mut user) = session_user(&state, req.headers()).await else {
        return ApiError(StatusCode::UNAUTHORIZED, "Nicht angemeldet".into()).into_response();
    };
    // Automatische Abfragen (Status alle paar Sekunden) zählen nicht als Aktivität
    let passive = req.headers().get("x-sbc-poll").is_some();
    let refresh = !passive && now() - user.seen_at > 60;
    if refresh {
        user.seen_at = now();
    }
    req.extensions_mut().insert(user.clone());
    let mut res = next.run(req).await;
    if refresh {
        res.headers_mut()
            .append(header::SET_COOKIE, session_cookie(&state.cfg, &user));
    }
    res
}

/// Änderungen nur für Admins mit frischer Anmeldung (≤ 30 min).
fn require_admin(user: &auth::SessionUser) -> ApiResult<()> {
    if user.role != Role::Admin {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            format!("Dafür ist die Rolle {} nötig", crate::oidc::ROLE_ADMIN),
        ));
    }
    if !user.is_fresh(now()) {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "REAUTH: Für Änderungen bitte erneut anmelden (Anmeldung älter als 30 Minuten)".into(),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Anmeldung über Microsoft Entra ID
// ---------------------------------------------------------------------------

fn login_error(msg: &str) -> Response {
    let url =
        reqwest::Url::parse_with_params("http://x/", &[("login_error", msg)]).expect("gültige URL");
    Redirect::to(&format!("/login?{}", url.query().unwrap_or(""))).into_response()
}

#[derive(Deserialize)]
pub struct LoginQuery {
    reauth: Option<String>,
}

/// Startet die Anmeldung: state, nonce und PKCE-Verifier im kurzlebigen, signierten Cookie
/// (SameSite=Lax, damit es beim Rücksprung von Microsoft mitgeschickt wird).
pub async fn auth_login(State(state): State<Shared>, Query(q): Query<LoginQuery>) -> Response {
    let st = crate::oidc::random_urlsafe(24);
    let nonce = crate::oidc::random_urlsafe(24);
    let verifier = crate::oidc::random_urlsafe(48);
    let flow = auth::make_token(
        &state.cfg.session_secret,
        &format!("{st}\t{nonce}\t{verifier}"),
        600,
    );
    let force = q.reauth.is_some();
    let mut res =
        Redirect::to(&state.entra.authorize_url(&st, &nonce, &verifier, force)).into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        cookie(
            &state.cfg,
            auth::flow_cookie_name(state.cfg.cookie_secure),
            &flow,
            600,
        ),
    );
    res
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

pub async fn auth_callback(
    State(state): State<Shared>,
    headers: axum::http::HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let flow_name = auth::flow_cookie_name(state.cfg.cookie_secure);
    let clear_flow = cookie(&state.cfg, flow_name, "", 0);
    let finish = |mut res: Response| {
        res.headers_mut()
            .append(header::SET_COOKIE, clear_flow.clone());
        res
    };

    if let Some(err) = q.error {
        let desc = q.error_description.unwrap_or_default();
        tracing::warn!(
            "Anmeldung von Entra ID abgelehnt: {err} {}",
            desc.lines().next().unwrap_or("")
        );
        return finish(login_error(&format!(
            "Microsoft hat die Anmeldung abgelehnt ({err})."
        )));
    }
    let flow = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|c| auth::cookie_value(c, flow_name))
        .and_then(|t| auth::verify_token(&state.cfg.session_secret, &t));
    let Some(flow) = flow else {
        return finish(login_error(
            "Anmeldung abgelaufen oder ungültig. Bitte erneut anmelden.",
        ));
    };
    let parts: Vec<&str> = flow.split('\t').collect();
    let (Some(code), Some(got_state), [expected_state, nonce, verifier]) =
        (q.code, q.state, parts.as_slice())
    else {
        return finish(login_error(
            "Anmeldung unvollständig. Bitte erneut anmelden.",
        ));
    };
    if !auth::constant_eq(&got_state, expected_state) {
        return finish(login_error(
            "Anmeldung ungültig (state). Bitte erneut anmelden.",
        ));
    }

    match state.entra.complete(&code, verifier, nonce).await {
        Ok(user) => {
            tracing::info!(
                "Anmeldung: {} ({}, Rolle {}, MFA: {})",
                user.upn,
                user.oid,
                user.role.as_str(),
                user.amr.join(", ")
            );
            let t = now();
            let session = auth::SessionUser {
                upn: user.upn,
                name: user.name,
                role: user.role,
                login_at: t,
                seen_at: t,
            };
            let mut res = Redirect::to("/").into_response();
            res.headers_mut()
                .insert(header::SET_COOKIE, session_cookie(&state.cfg, &session));
            finish(res)
        }
        Err(e) => {
            tracing::warn!("Anmeldung fehlgeschlagen: {e}");
            finish(login_error(&e))
        }
    }
}

/// Abmelden (POST mit CSRF-Header): Cookie löschen, danach Abmeldung bei Entra ID.
pub async fn auth_logout(State(state): State<Shared>, headers: axum::http::HeaderMap) -> Response {
    if headers
        .get("x-requested-with")
        .map(|v| v != "sbc-gui")
        .unwrap_or(true)
    {
        return ApiError(StatusCode::FORBIDDEN, "Ungültige Anfrage".into()).into_response();
    }
    if let Some(u) = session_user(&state, &headers).await {
        tracing::info!("Abmeldung: {}", u.upn);
        if let Some(token) = session_token(&state, &headers) {
            let t = now();
            let mut revoked = state.revoked.lock().await;
            // Abgelaufene Einträge entfernen, dann das aktuelle Cookie sperren
            revoked.retain(|_, until| *until > t);
            revoked.insert(token_hash(&token), t + auth::SESSION_MAX_SECS);
        }
    }
    let mut res = Json(json!({ "logout_url": state.entra.logout_url() })).into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        cookie(
            &state.cfg,
            auth::session_cookie_name(state.cfg.cookie_secure),
            "",
            0,
        ),
    );
    res
}

pub async fn me(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> Json<Value> {
    let t = now();
    Json(json!({
        "upn": user.upn,
        "name": user.name,
        "role": user.role.as_str(),
        "fresh_secs": (auth::FRESH_LOGIN_SECS - (t - user.login_at)).max(0),
        "session_secs": user.remaining(t),
        "sbc_fqdn": state.cfg.sbc_fqdn,
        "version": crate::version::VERSION,
    }))
}

pub async fn version() -> Json<Value> {
    Json(crate::version::info())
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
            out.push(Profile {
                name: cols[0].to_string(),
                data: cols[2].to_string(),
                state: cols[3].to_string(),
            });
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
    let days_left = chrono::NaiveDateTime::parse_from_str(
        info.not_after.trim_end_matches('Z'),
        "%Y-%m-%d %H:%M:%S",
    )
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
    let Ok(meta) = std::fs::metadata(&cfg.settings_file) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    let started = std::time::SystemTime::now() - Duration::from_secs(uptime_sec);
    modified > started
}

pub async fn status(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> ApiResult<Json<Value>> {
    let cfg = &state.cfg;
    let out = esl::api_many(
        &cfg.esl_addr,
        &cfg.esl_password,
        &[
            "version short",
            "uptime",
            "status",
            "sofia status",
            "sofia xmlstatus gateway",
        ],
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
        // Hinweise zur Sicherheit für die Übersicht
        "tls_verify_off": settings::effective(&cfg.settings_file)
            .get("TLS_VERIFY_POLICY")
            .map(|(v, _)| v == "none")
            .unwrap_or(false),
        "fraud_alert": state.cdr.fraud_alert(&cfg.settings_file).await,
        // Zertifikat der App bei Entra ID: nur für Admins
        "entra_cert": (user.role == Role::Admin).then(|| json!({
            "subject": state.entra.cert.subject,
            "not_after": state.entra.cert.not_after,
            "days_left": state.entra.cert.days_left(),
            "sha1": state.entra.cert.sha1,
        })),
    })))
}

// ---------------------------------------------------------------------------
// Gespräche
// ---------------------------------------------------------------------------

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Rufnummer für Leser kürzen: +41791234567 -> +41 79 *** ** 67
fn mask_number(n: &str) -> String {
    let digits: Vec<char> = n.chars().collect();
    if digits.len() <= 6 {
        return n.to_string();
    }
    let keep_start = digits.len().min(5);
    let start: String = digits[..keep_start].iter().collect();
    let end: String = digits[digits.len() - 2..].iter().collect();
    format!("{start}…{end}")
}

pub async fn calls(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> ApiResult<Json<Value>> {
    let admin = user.role == Role::Admin;
    let num = |v: String| if admin { v } else { mask_number(&v) };
    let cfg = &state.cfg;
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
    let calls: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "uuid": s(r, "uuid"),
                "created_epoch": s(r, "created_epoch").parse::<i64>().unwrap_or(0),
                "direction": s(r, "direction"),
                "a_channel": s(r, "name"),
                "b_channel": s(r, "b_name"),
                "cid_num": num(s(r, "cid_num")),
                "dest": num(s(r, "dest")),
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

pub async fn hangup(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Path(uuid): Path<String>,
) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    if !valid_uuid(&uuid) {
        return Err(bad_request("Ungültige UUID"));
    }
    let cfg = &state.cfg;
    let res = esl::api(
        &cfg.esl_addr,
        &cfg.esl_password,
        &format!("uuid_kill {uuid} MANAGER_REQUEST"),
    )
    .await?;
    tracing::info!("Gespräch {uuid} beendet durch {}: {}", user.upn, res.trim());
    Ok(Json(json!({ "result": res.trim() })))
}

// ---------------------------------------------------------------------------
// Aktionen
// ---------------------------------------------------------------------------

pub async fn action(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Path(name): Path<String>,
) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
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
    tracing::info!("Aktion {name} durch {}: {}", user.upn, res.trim());
    Ok(Json(json!({ "result": res.trim() })))
}

// ---------------------------------------------------------------------------
// Log
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct HistoryQuery {
    days: Option<u32>,
}

/// Anrufverlauf (Metadaten). Enthält Rufnummern, darum nur für Admins.
pub async fn history(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Query(q): Query<HistoryQuery>,
) -> ApiResult<Json<Value>> {
    require_admin_view(&user)?;
    let store = &state.cdr;
    if !store.enabled() {
        return Ok(Json(
            json!({ "enabled": false, "retention_days": 0, "calls": [] }),
        ));
    }
    let rows = store.query(q.days.unwrap_or(7), chrono::Utc::now()).await;
    Ok(Json(json!({
        "enabled": true,
        "retention_days": store.retention_days(),
        "calls": rows,
    })))
}

#[derive(Deserialize)]
pub struct LogQuery {
    limit: Option<usize>,
}

/// Das Log enthält Rufnummern und SIP-Details, darum nur für Admins.
fn require_admin_view(user: &auth::SessionUser) -> ApiResult<()> {
    if user.role != Role::Admin {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            format!("Nur mit der Rolle {} sichtbar", crate::oidc::ROLE_ADMIN),
        ));
    }
    Ok(())
}

pub async fn logs(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Query(q): Query<LogQuery>,
) -> ApiResult<Json<Value>> {
    require_admin_view(&user)?;
    let lines = state.logs.recent(q.limit.unwrap_or(500).min(1000)).await;
    Ok(Json(json!({ "lines": lines })))
}

pub async fn logs_stream(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    require_admin_view(&user)?;
    let rx = state.logs.tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|item| async move {
        match item {
            Ok(line) => Some(Ok(Event::default().data(line))),
            // Zu langsamer Client: verpasste Zeilen überspringen
            Err(_) => Some(Ok(Event::default().event("gap").data("…"))),
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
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

pub async fn put_settings(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Json(body): Json<SettingsUpdate>,
) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    let path = &state.cfg.settings_file;
    let mut current = settings::load_overrides(path);
    let effective = settings::effective(path);

    for (key, raw) in &body.values {
        let f = settings::field(key)
            .ok_or_else(|| bad_request(format!("Unbekannte Einstellung: {key}")))?;
        let value = raw.trim().to_string();
        if matches!(f.kind, settings::Kind::Password) && value.is_empty() {
            continue; // leer = unverändert
        }
        settings::validate(key, &value).map_err(bad_request)?;
        // Nur speichern, wenn der Wert vom bisher wirksamen abweicht oder schon überschrieben war
        let unchanged = effective
            .get(key)
            .map(|(v, _)| v == &value)
            .unwrap_or(false);
        if unchanged && !current.contains_key(key) {
            continue;
        }
        current.insert(key.clone(), value);
    }

    settings::save(path, &current).map_err(|e| {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Speichern fehlgeschlagen: {e}"),
        )
    })?;
    tracing::info!(
        "Einstellungen gespeichert durch {} ({} Werte überschrieben)",
        user.upn,
        current.len()
    );
    Ok(Json(json!({ "saved": current.len() })))
}

pub async fn reset_settings(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    match std::fs::remove_file(&state.cfg.settings_file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
    tracing::info!(
        "Einstellungen der Weboberfläche zurückgesetzt durch {}",
        user.upn
    );
    Ok(Json(json!({ "reset": true })))
}

#[derive(Deserialize)]
pub struct ApplyRequest {
    mode: String,
}

/// Übernimmt die Einstellungen, indem FreeSWITCH beendet wird. Docker startet den
/// Container neu, und fs-prepare.sh erzeugt die Konfiguration mit den neuen Werten.
pub async fn apply(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Json(body): Json<ApplyRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    require_admin(&user)?;
    let cmd = match body.mode.as_str() {
        "graceful" => "fsctl shutdown elegant",
        "now" => "fsctl shutdown",
        _ => return Err(bad_request("mode muss graceful oder now sein")),
    };
    let cfg = &state.cfg;
    tracing::info!("Übernehmen der Einstellungen durch {}: {cmd}", user.upn);
    if body.mode == "graceful" {
        let uptime = esl::api(&cfg.esl_addr, &cfg.esl_password, "uptime").await?;
        *state.shutdown_requested.lock().await = Some(uptime.trim().parse().unwrap_or(0));
    }
    // FreeSWITCH trennt die Verbindung beim Beenden oft vor der Antwort
    let _ = tokio::time::timeout(
        Duration::from_secs(3),
        esl::api(&cfg.esl_addr, &cfg.esl_password, cmd),
    )
    .await;
    Ok((StatusCode::ACCEPTED, Json(json!({ "accepted": true }))))
}

#[cfg(test)]
mod tests {

    #[test]
    fn masks_numbers_for_readers() {
        assert_eq!(super::mask_number("+41791234567"), "+4179…67");
        assert_eq!(super::mask_number("112"), "112");
    }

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
        assert!(!valid_uuid(
            "6b98b087-a989-4754-9828-611fc492984b; shutdown"
        ));
    }
}
