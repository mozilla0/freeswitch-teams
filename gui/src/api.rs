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
    pub recorder: Arc<crate::recorder::Uploader>,
    pub media: Arc<crate::media::MediaMonitor>,
    pub cluster: Option<Arc<crate::cluster::Cluster>>,
    pub entra: Arc<Entra>,
    pub graph: Arc<crate::graph::Graph>,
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
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; media-src 'self'; \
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

/// Status dieses Knotens (ohne benutzerabhängige Angaben).
pub async fn node_status(state: &AppState) -> ApiResult<Value> {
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
    let recording = {
        let numbers = settings::effective(&cfg.settings_file)
            .get("RECORDING_NUMBERS")
            .map(|(v, _)| v.clone())
            .unwrap_or_default();
        let mut r = state.recorder.status().await;
        r["active"] = json!(!numbers.trim().is_empty());
        r
    };
    Ok(json!({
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
        "abuse_alert": state.cdr.abuse_alert(&cfg.settings_file).await,
        "provider_open": settings::effective(&cfg.settings_file)
            .get("PROVIDER_ALLOWED_CIDRS")
            .map(|(v, _)| v.trim().is_empty())
            .unwrap_or(true),
        "rtp_unprotected": settings::effective(&cfg.settings_file)
            .get("RTP_AUTO_ADJUST")
            .map(|(v, _)| v == "on")
            .unwrap_or(false),
        "gui_version": crate::version::VERSION,
        "recording": recording,
        "settings_hash": state.cluster.as_ref().map(|c| crate::cluster::settings_hash(
            &settings::load_overrides(&cfg.settings_file), &c.no_sync)),
    }))
}

/// Kurzfassung eines Knotenstatus für die Übersicht «Knoten».
fn node_summary(name: &str, role: &str, st: Result<&Value, &str>) -> Value {
    match st {
        Ok(st) => {
            let gws = st["gateways"].as_array().cloned().unwrap_or_default();
            let up = gws.iter().filter(|g| g["status"] == "UP").count();
            let provider_reg = gws
                .iter()
                .any(|g| g["name"] == "provider" && g["state"] == "REGED");
            json!({
                "name": name, "role": role, "reachable": true,
                "version": st["gui_version"], "fs_version": st["version"],
                "uptime_sec": st["uptime_sec"], "sessions": st["sessions"],
                "gateways_up": up, "gateways_total": gws.len(),
                "provider_registered": provider_reg,
                "settings_hash": st["settings_hash"],
                "shutdown_pending": st["shutdown_pending"],
            })
        }
        Err(e) => json!({ "name": name, "role": role, "reachable": false, "error": e }),
    }
}

pub async fn status(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> ApiResult<Json<Value>> {
    let mut st = node_status(&state).await?;
    // Zertifikat der App bei Entra ID: nur für Admins
    st["entra_cert"] = if user.role == Role::Admin {
        json!({
            "subject": state.entra.cert.subject,
            "not_after": state.entra.cert.not_after,
            "days_left": state.entra.cert.days_left(),
            "sha1": state.entra.cert.sha1,
        })
    } else {
        Value::Null
    };
    if let Some(c) = &state.cluster {
        let local = node_summary(&c.name, c.role.as_str(), Ok(&st));
        let mut nodes = vec![local];
        let mut differ = false;
        if c.is_primary() {
            let peer = c.call("status", &json!({})).await;
            let peer_name = peer
                .as_ref()
                .ok()
                .and_then(|p| p["node"].as_str().map(str::to_string))
                .unwrap_or_else(|| "Sekundärknoten".into());
            if let Ok(p) = &peer {
                differ = p["status"]["settings_hash"] != st["settings_hash"];
            }
            nodes.push(node_summary(
                &peer_name,
                "secondary",
                peer.as_ref().map(|p| &p["status"]).map_err(String::as_str),
            ));
        }
        st["cluster"] = json!({
            "role": c.role.as_str(),
            "name": c.name,
            "nodes": nodes,
            "settings_differ": differ,
        });
    }
    Ok(Json(st))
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

/// Laufende Gespräche dieses Knotens (volle Nummern).
pub async fn node_calls(state: &AppState) -> ApiResult<Vec<Value>> {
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
    let mut out = Vec::with_capacity(rows.len());
    for r in &rows {
        let media = state
            .media
            .call_media(
                &s(r, "uuid"),
                &s(r, "name"),
                &s(r, "b_uuid"),
                &s(r, "b_name"),
            )
            .await;
        out.push(json!({
                "media": media,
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
        }));
    }
    Ok(out)
}

fn local_node_name(state: &AppState) -> String {
    state
        .cluster
        .as_ref()
        .map(|c| c.name.clone())
        .unwrap_or_default()
}

pub async fn calls(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> ApiResult<Json<Value>> {
    let admin = user.role == Role::Admin;
    let mut all: Vec<Value> = node_calls(&state)
        .await?
        .into_iter()
        .map(|mut c| {
            c["node"] = json!(local_node_name(&state));
            c
        })
        .collect();
    let mut peer_error = None;
    if let Some(c) = state.cluster.as_ref().filter(|c| c.is_primary()) {
        match c.call("calls", &json!({})).await {
            Ok(v) => {
                let node = v["node"].clone();
                for mut call in v["calls"].as_array().cloned().unwrap_or_default() {
                    call["node"] = node.clone();
                    all.push(call);
                }
            }
            Err(e) => peer_error = Some(e),
        }
    }
    if !admin {
        for c in &mut all {
            for k in ["cid_num", "dest"] {
                let masked = mask_number(c[k].as_str().unwrap_or(""));
                c[k] = json!(masked);
            }
        }
    }
    Ok(Json(json!({ "calls": all, "peer_error": peer_error })))
}

fn valid_uuid(u: &str) -> bool {
    u.len() == 36 && u.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

#[derive(Deserialize)]
pub struct NodeQuery {
    node: Option<String>,
}

pub async fn node_hangup(state: &AppState, uuid: &str) -> ApiResult<String> {
    if !valid_uuid(uuid) {
        return Err(bad_request("Ungültige UUID"));
    }
    let cfg = &state.cfg;
    let res = esl::api(
        &cfg.esl_addr,
        &cfg.esl_password,
        &format!("uuid_kill {uuid} MANAGER_REQUEST"),
    )
    .await?;
    Ok(res.trim().to_string())
}

pub async fn hangup(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Path(uuid): Path<String>,
    Query(q): Query<NodeQuery>,
) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    if let (Some(c), Some(node)) = (state.cluster.as_ref(), q.node.as_deref()) {
        if c.is_primary() && node != c.name {
            let res = c
                .call("hangup", &json!({ "uuid": uuid }))
                .await
                .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e))?;
            tracing::info!("Gespräch {uuid} auf {node} beendet durch {}", user.upn);
            return Ok(Json(json!({ "result": res["result"] })));
        }
    }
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
    if name == "test-mail" {
        return test_mail(&state, &user).await;
    }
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

/// Test-Mail an ALERT_MAIL_TO aus ALERT_MAIL_FROM (prüft Einstellungen und Senderecht)
async fn test_mail(state: &AppState, user: &auth::SessionUser) -> ApiResult<Json<Value>> {
    let eff = settings::effective(&state.cfg.settings_file);
    let get = |k: &str| {
        eff.get(k)
            .map(|(v, _)| v.trim().to_string())
            .unwrap_or_default()
    };
    let (from, to) = (get("ALERT_MAIL_FROM"), get("ALERT_MAIL_TO"));
    if from.is_empty() || to.is_empty() {
        return Err(bad_request(
            "Für die Test-Mail «Absender der Warnungen» und «Warnungen per E-Mail an» ausfüllen",
        ));
    }
    let fqdn = &state.cfg.sbc_fqdn;
    let body = format!(
        "Test-Mail des SBC {fqdn}, ausgelöst von {} in der Weboberfläche.\n\n\
         Kommt diese Nachricht an, funktionieren die Warnungen per E-Mail.\n",
        user.upn
    );
    let recipients = crate::alert::recipients(&to);
    state
        .graph
        .send_mail(&from, &recipients, &format!("SBC {fqdn}: Test-Mail"), &body)
        .await
        .map_err(|e| {
            tracing::warn!("Test-Mail: {e}");
            bad_request(format!("Test-Mail nicht verschickt: {e}"))
        })?;
    tracing::info!("Test-Mail an {to} verschickt durch {}", user.upn);
    Ok(Json(
        json!({ "result": format!("Test-Mail an {to} verschickt") }),
    ))
}

// ---------------------------------------------------------------------------
// Log
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct HistoryQuery {
    days: Option<u32>,
}

/// Anrufverlauf (Metadaten). Enthält Rufnummern, darum nur für Admins.
/// Verlauf dieses Knotens; `recording_local` zeigt, ob die Aufnahme hier noch liegt
async fn node_history(state: &AppState, days: u32) -> Vec<Value> {
    let local_recs = state.recorder.local_uuids().await;
    state
        .cdr
        .query(days, chrono::Utc::now())
        .await
        .into_iter()
        .map(|r| {
            let available = r.recorded && local_recs.contains(&r.uuid);
            let mut v = json!(r);
            v["recording_local"] = json!(available);
            v
        })
        .collect()
}

/// Grösste Aufnahme, die vom anderen Knoten geholt wird (ca. 30 Minuten)
const MAX_PEER_RECORDING: usize = 20 * 1024 * 1024;

/// Aufnahme anhören (nur Admins, solange sie noch auf dem Knoten liegt)
pub async fn recording_audio(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Path(uuid): Path<String>,
    Query(q): Query<NodeQuery>,
) -> ApiResult<Response> {
    require_admin_view(&user)?;
    if !valid_uuid(&uuid) {
        return Err(bad_request("Ungültige UUID"));
    }
    let peer = state
        .cluster
        .as_ref()
        .filter(|c| c.is_primary() && q.node.as_deref().is_some_and(|n| n != c.name));
    let data = if let Some(c) = peer {
        use base64::Engine;
        let v = c
            .call("recording", &json!({ "uuid": uuid }))
            .await
            .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e))?;
        base64::engine::general_purpose::STANDARD
            .decode(v["data"].as_str().unwrap_or(""))
            .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e.to_string()))?
    } else {
        let path = state.recorder.find(&uuid).await.ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                "Aufnahme nicht mehr vorhanden (übertragen oder gelöscht)".into(),
            )
        })?;
        tokio::fs::read(&path)
            .await
            .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    };
    // Zugriff auf Aufnahmen protokollieren (Nachvollziehbarkeit)
    tracing::info!("Aufnahme {uuid} angehört durch {}", user.upn);
    Ok((
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("audio/wav")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        data,
    )
        .into_response())
}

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
    let days = q.days.unwrap_or(7);
    let local = local_node_name(&state);
    let mut rows = node_history(&state, days).await;
    for r in &mut rows {
        r["node"] = json!(local);
    }
    let mut peer_error = None;
    if let Some(c) = state.cluster.as_ref().filter(|c| c.is_primary()) {
        match c.call("history", &json!({ "days": days })).await {
            Ok(v) => {
                let node = v["node"].clone();
                for mut r in v["calls"].as_array().cloned().unwrap_or_default() {
                    r["node"] = node.clone();
                    rows.push(r);
                }
                rows.sort_by_key(|r| std::cmp::Reverse(r["start"].as_i64().unwrap_or(0)));
            }
            Err(e) => peer_error = Some(e),
        }
    }
    Ok(Json(json!({
        "enabled": true,
        "retention_days": store.retention_days(),
        "country_code": settings::effective(&state.cfg.settings_file)
            .get("DEFAULT_COUNTRY_CODE")
            .map(|(v, _)| v.clone())
            .unwrap_or_else(|| "41".into()),
        "calls": rows,
        "peer_error": peer_error,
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

/// Auf dem Sekundärknoten werden Einstellungen vom Primärknoten verwaltet.
fn require_not_secondary(state: &AppState) -> ApiResult<()> {
    if state.cluster.as_ref().is_some_and(|c| !c.is_primary()) {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Dieser Knoten wird vom Primärknoten verwaltet. Einstellungen dort ändern.".into(),
        ));
    }
    Ok(())
}

/// Einstellungen an den Sekundärknoten übertragen (ohne CLUSTER_NO_SYNC).
async fn sync_settings(state: &AppState) -> Option<Result<(), String>> {
    let c = state.cluster.as_ref().filter(|c| c.is_primary())?;
    let mut values = settings::load_overrides(&state.cfg.settings_file);
    values.retain(|k, _| !c.no_sync.contains(k));
    // Eigene Audiodateien mitschicken (null = keine, auf dem Sekundärknoten löschen)
    use base64::Engine;
    let mut sounds = serde_json::Map::new();
    for kind in crate::sound::KINDS {
        let data = tokio::fs::read(crate::sound::custom_path(&state.cfg.settings_file, kind))
            .await
            .ok()
            .map(|d| base64::engine::general_purpose::STANDARD.encode(d));
        sounds.insert(kind.key().into(), json!(data));
    }
    Some(
        c.call("settings", &json!({ "values": values, "sounds": sounds }))
            .await
            .map(|_| ()),
    )
}

fn sync_json(r: Option<Result<(), String>>) -> Value {
    match r {
        None => Value::Null,
        Some(Ok(())) => json!({ "ok": true }),
        Some(Err(e)) => json!({ "ok": false, "error": e }),
    }
}

/// Vom Primärknoten übertragene Einstellungen speichern. Werte in CLUSTER_NO_SYNC
/// (z. B. eigene Zugangsdaten beim Provider) bleiben auf diesem Knoten erhalten.
pub fn store_synced_settings(
    state: &AppState,
    incoming: BTreeMap<String, String>,
) -> Result<usize, String> {
    let c = state.cluster.as_ref().ok_or("Kein Cluster konfiguriert")?;
    if c.is_primary() {
        return Err("Der Primärknoten nimmt keine Einstellungen entgegen".into());
    }
    let path = &state.cfg.settings_file;
    let mut next: BTreeMap<String, String> = settings::load_overrides(path)
        .into_iter()
        .filter(|(k, _)| c.no_sync.contains(k))
        .collect();
    for (k, v) in incoming {
        if c.no_sync.contains(&k) {
            continue;
        }
        settings::field(&k).ok_or(format!("Unbekannte Einstellung: {k}"))?;
        settings::validate(&k, &v)?;
        next.insert(k, v);
    }
    settings::save(path, &next).map_err(|e| e.to_string())?;
    Ok(next.len())
}

/// Eigene Audiodateien vom Primärknoten übernehmen (null = löschen)
async fn store_synced_sounds(state: &AppState, sounds: &Value) -> Result<(), String> {
    for kind in crate::sound::KINDS {
        // Fehlt der Eintrag (ältere Version), bleibt die Datei unverändert
        let Some(v) = sounds.get(kind.key()) else {
            continue;
        };
        let path = crate::sound::custom_path(&state.cfg.settings_file, kind);
        match v.as_str() {
            None => match tokio::fs::remove_file(&path).await {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            },
            Some(b64) => {
                use base64::Engine;
                let data = base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|e| e.to_string())?;
                if !crate::sound::is_own_wav(&data) {
                    return Err(format!("Ungültige Datei für {}", kind.label()));
                }
                if tokio::fs::read(&path).await.ok().as_deref() != Some(&data[..]) {
                    crate::sound::store(&path, &data)
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Ansage vor der Aufzeichnung und Wartemusik
// ---------------------------------------------------------------------------

fn sound_kind(kind: &str) -> ApiResult<crate::sound::SoundKind> {
    crate::sound::SoundKind::parse(kind)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Unbekannte Audiodatei".into()))
}

async fn sound_json(state: &AppState, kind: crate::sound::SoundKind) -> Value {
    let path = crate::sound::custom_path(&state.cfg.settings_file, kind);
    let custom = match tokio::fs::read(&path).await {
        Ok(d) => {
            let modified = tokio::fs::metadata(&path)
                .await
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            json!({
                "seconds": crate::sound::wav_seconds(&d).map(|s| (s * 10.0).round() / 10.0),
                "modified": modified,
            })
        }
        Err(_) => Value::Null,
    };
    json!({ "custom": custom, "max_seconds": kind.max_seconds() })
}

pub async fn sound_info(
    State(state): State<Shared>,
    Path(kind): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(sound_json(&state, sound_kind(&kind)?).await))
}

/// Zum Anhören: mitgelieferte Variante oder eigene Datei
pub async fn sound_audio(
    State(state): State<Shared>,
    Path((kind, variant)): Path<(String, String)>,
) -> ApiResult<Response> {
    let kind = sound_kind(&kind)?;
    let data = if variant == "eigene" {
        tokio::fs::read(crate::sound::custom_path(&state.cfg.settings_file, kind))
            .await
            .map_err(|_| {
                ApiError(
                    StatusCode::NOT_FOUND,
                    "Keine eigene Datei hochgeladen".into(),
                )
            })?
    } else {
        kind.builtin()
            .iter()
            .find(|(k, _)| *k == variant)
            .map(|(_, d)| d.to_vec())
            .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Unbekannte Variante".into()))?
    };
    Ok((
        [
            (header::CONTENT_TYPE, HeaderValue::from_static("audio/wav")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        data,
    )
        .into_response())
}

/// Eigene Datei hochladen: wird umgewandelt und auf den Sekundärknoten übertragen
pub async fn sound_upload(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Path(kind): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let kind = sound_kind(&kind)?;
    require_admin(&user)?;
    require_not_secondary(&state)?;
    let wav = tokio::task::spawn_blocking(move || crate::sound::convert(&body, kind))
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(bad_request)?;
    let path = crate::sound::custom_path(&state.cfg.settings_file, kind);
    crate::sound::store(&path, &wav).await.map_err(|e| {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{} speichern: {e}", kind.label()),
        )
    })?;
    tracing::info!("Eigene {} hochgeladen durch {}", kind.label(), user.upn);
    let sync = sync_settings(&state).await;
    let mut info = sound_json(&state, kind).await;
    info["sync"] = sync_json(sync);
    Ok(Json(info))
}

pub async fn sound_delete(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Path(kind): Path<String>,
) -> ApiResult<Json<Value>> {
    let kind = sound_kind(&kind)?;
    require_admin(&user)?;
    require_not_secondary(&state)?;
    let path = crate::sound::custom_path(&state.cfg.settings_file, kind);
    match tokio::fs::remove_file(&path).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            return Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
        }
        _ => {}
    }
    tracing::info!("Eigene {} gelöscht durch {}", kind.label(), user.upn);
    let sync = sync_settings(&state).await;
    let mut info = sound_json(&state, kind).await;
    info["sync"] = sync_json(sync);
    Ok(Json(info))
}

pub async fn sync_now(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    let r = sync_settings(&state).await;
    tracing::info!(
        "Einstellungen an Sekundärknoten übertragen durch {}",
        user.upn
    );
    Ok(Json(json!({ "sync": sync_json(r) })))
}

pub async fn put_settings(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Json(body): Json<SettingsUpdate>,
) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    require_not_secondary(&state)?;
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
    let sync = sync_settings(&state).await;
    Ok(Json(
        json!({ "saved": current.len(), "sync": sync_json(sync) }),
    ))
}

pub async fn reset_settings(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
) -> ApiResult<Json<Value>> {
    require_admin(&user)?;
    require_not_secondary(&state)?;
    match std::fs::remove_file(&state.cfg.settings_file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())),
    }
    tracing::info!(
        "Einstellungen der Weboberfläche zurückgesetzt durch {}",
        user.upn
    );
    let sync = sync_settings(&state).await;
    Ok(Json(json!({ "reset": true, "sync": sync_json(sync) })))
}

#[derive(Deserialize)]
pub struct ApplyRequest {
    mode: String,
}

/// Übernimmt die Einstellungen, indem FreeSWITCH beendet wird. Docker startet den
/// Container neu, und fs-prepare.sh erzeugt die Konfiguration mit den neuen Werten.
/// FreeSWITCH auf diesem Knoten neu starten («graceful» oder «now»).
pub async fn node_apply(state: &AppState, mode: &str) -> ApiResult<()> {
    let cmd = match mode {
        "graceful" => "fsctl shutdown elegant",
        "now" => "fsctl shutdown",
        _ => return Err(bad_request("mode muss graceful oder now sein")),
    };
    let cfg = &state.cfg;
    tracing::info!("Übernehmen der Einstellungen: {cmd}");
    if mode == "graceful" {
        let uptime = esl::api(&cfg.esl_addr, &cfg.esl_password, "uptime").await?;
        *state.shutdown_requested.lock().await = Some(uptime.trim().parse().unwrap_or(0));
    }
    // FreeSWITCH trennt die Verbindung beim Beenden oft vor der Antwort
    let _ = tokio::time::timeout(
        Duration::from_secs(3),
        esl::api(&cfg.esl_addr, &cfg.esl_password, cmd),
    )
    .await;
    Ok(())
}

pub async fn apply(
    State(state): State<Shared>,
    Extension(user): Extension<auth::SessionUser>,
    Json(body): Json<ApplyRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    require_admin(&user)?;
    require_not_secondary(&state)?;
    if body.mode != "graceful" && body.mode != "now" {
        return Err(bad_request("mode muss graceful oder now sein"));
    }
    tracing::info!("Übernehmen ({}) durch {}", body.mode, user.upn);
    let Some(c) = state.cluster.clone().filter(|c| c.is_primary()) else {
        node_apply(&state, &body.mode).await?;
        return Ok((StatusCode::ACCEPTED, Json(json!({ "accepted": true }))));
    };
    if body.mode == "graceful" {
        // Beide warten, bis kein Gespräch läuft – Teams weicht bei Bedarf auf den anderen aus
        let peer = c.call("apply", &json!({ "mode": "graceful" })).await;
        node_apply(&state, "graceful").await?;
        return Ok((
            StatusCode::ACCEPTED,
            Json(json!({ "accepted": true, "peer": sync_json(Some(peer.map(|_| ()))) })),
        ));
    }
    // Sofort: nacheinander, damit immer ein Knoten Anrufe annimmt
    let st = state.clone();
    tokio::spawn(async move {
        if let Err(e) = c.call("apply", &json!({ "mode": "now" })).await {
            tracing::warn!("Neustart des Sekundärknotens fehlgeschlagen: {e}");
        }
        // Warten, bis der Sekundärknoten wieder Gespräche vermitteln kann (höchstens 3 Minuten)
        tokio::time::sleep(Duration::from_secs(10)).await;
        for _ in 0..34 {
            if let Ok(v) = c.call("status", &json!({})).await {
                let ok = v["status"]["profiles"]
                    .as_array()
                    .map(|p| {
                        !p.is_empty()
                            && p.iter()
                                .all(|p| p["state"].as_str().unwrap_or("").starts_with("RUNNING"))
                    })
                    .unwrap_or(false);
                if ok {
                    break;
                }
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        if let Err(e) = node_apply(&st, "now").await {
            tracing::warn!("Neustart dieses Knotens fehlgeschlagen: {}", e.1);
        }
    });
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "accepted": true, "staggered": true })),
    ))
}

// ---------------------------------------------------------------------------
// Knoten-Schnittstelle (nur über CLUSTER_BIND erreichbar)
// ---------------------------------------------------------------------------

pub async fn cluster_endpoint(
    State(state): State<Shared>,
    Path(op): Path<String>,
    Json(env): Json<crate::cluster::Envelope>,
) -> Response {
    let Some(c) = state.cluster.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let req = match c.open(&format!("req|{op}"), &env).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("Knoten-Schnittstelle: Anfrage «{op}» abgewiesen: {e}");
            return (StatusCode::FORBIDDEN, "abgewiesen").into_response();
        }
    };
    let result: Result<Value, String> = async {
        match op.as_str() {
            "status" => Ok(json!({ "status": node_status(&state).await.map_err(|e| e.1)? })),
            "calls" => Ok(json!({ "calls": node_calls(&state).await.map_err(|e| e.1)? })),
            "history" => {
                let days = req["days"].as_u64().unwrap_or(7) as u32;
                let rows = node_history(&state, days).await;
                Ok(json!({ "calls": rows }))
            }
            "recording" => {
                use base64::Engine;
                let uuid = req["uuid"].as_str().unwrap_or("");
                let path = state
                    .recorder
                    .find(uuid)
                    .await
                    .ok_or("Aufnahme nicht mehr vorhanden")?;
                let data = tokio::fs::read(&path).await.map_err(|e| e.to_string())?;
                if data.len() > MAX_PEER_RECORDING {
                    return Err("Aufnahme zu gross für die Übertragung zwischen den Knoten".into());
                }
                Ok(json!({ "data": base64::engine::general_purpose::STANDARD.encode(data) }))
            }
            "hangup" => {
                let uuid = req["uuid"].as_str().unwrap_or("");
                Ok(json!({ "result": node_hangup(&state, uuid).await.map_err(|e| e.1)? }))
            }
            "settings" => {
                let values: BTreeMap<String, String> =
                    serde_json::from_value(req["values"].clone()).map_err(|e| e.to_string())?;
                let n = store_synced_settings(&state, values)?;
                // Ältere Primärknoten schicken kein Feld «sounds»: dann nichts ändern
                if let Some(sounds) = req.get("sounds") {
                    store_synced_sounds(&state, sounds).await?;
                }
                tracing::info!("Einstellungen vom Primärknoten übernommen ({n} Werte)");
                Ok(json!({ "saved": n }))
            }
            "apply" => {
                let mode = req["mode"].as_str().unwrap_or("");
                node_apply(&state, mode).await.map_err(|e| e.1)?;
                Ok(json!({ "accepted": true }))
            }
            _ => Err("Unbekannter Vorgang".into()),
        }
    }
    .await;
    let mut body = result.unwrap_or_else(|e| json!({ "error": e }));
    body["node"] = json!(c.name);
    Json(c.seal(&format!("res|{op}"), &body)).into_response()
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
