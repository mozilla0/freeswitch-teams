//! Weboberfläche für den FreeSWITCH-Teams-SBC.
//!
//! Spricht über den Event Socket (127.0.0.1:8021) mit FreeSWITCH, zeigt Status,
//! Gateways, Gespräche und Log und verwaltet ausgewählte Einstellungen.

mod api;
mod auth;
mod config;
mod esl;
mod logs;
mod settings;

use std::{io::BufRead, sync::Arc};

use axum::{
    http::header,
    middleware,
    response::IntoResponse,
    routing::{get, post},
    Router,
};
use tokio::sync::Mutex;

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");
const APP_CSS: &str = include_str!("../web/app.css");

async fn index() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], INDEX_HTML)
}

async fn app_js() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], APP_JS)
}

async fn app_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], APP_CSS)
}

async fn healthz() -> &'static str {
    "ok"
}

fn hash_password_cli() -> ! {
    eprint!("Neues Passwort für die Weboberfläche: ");
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        eprintln!("Konnte das Passwort nicht lesen");
        std::process::exit(1);
    }
    let password = line.trim_end_matches(['\r', '\n']);
    if password.chars().count() < 12 {
        eprintln!("\nDas Passwort muss mindestens 12 Zeichen lang sein.");
        std::process::exit(1);
    }
    match auth::hash_password(password) {
        Ok(hash) => {
            eprintln!("\nIn die .env eintragen (mit den einfachen Anführungszeichen):");
            println!("GUI_PASSWORD_HASH='{hash}'");
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("Fehler: {e}");
            std::process::exit(1);
        }
    }
}

#[tokio::main]
async fn main() {
    if std::env::args().nth(1).as_deref() == Some("hash-password") {
        hash_password_cli();
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("GUI_LOG").unwrap_or_else(|_| "sbc_gui=info".into()),
        )
        .with_target(false)
        .with_ansi(false)
        .init();

    let cfg = match config::Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("FEHLER: {e}");
            std::process::exit(1);
        }
    };

    let logs = logs::LogHub::new();
    logs.spawn(cfg.clone());

    let bind = cfg.bind;
    let state = Arc::new(api::AppState { cfg, logs, login_lock: Mutex::new(()), shutdown_requested: Mutex::new(None) });

    let api_routes = Router::new()
        .route("/login", post(api::login))
        .route("/logout", post(api::logout))
        .route("/me", get(api::me))
        .route("/status", get(api::status))
        .route("/calls", get(api::calls))
        .route("/calls/{uuid}/hangup", post(api::hangup))
        .route("/actions/{name}", post(api::action))
        .route("/logs", get(api::logs))
        .route("/logs/stream", get(api::logs_stream))
        .route("/settings", get(api::get_settings).put(api::put_settings).delete(api::reset_settings))
        .route("/apply", post(api::apply))
        .layer(middleware::from_fn_with_state(state.clone(), api::require_auth));

    let app = Router::new()
        .route("/", get(index))
        .route("/assets/app.js", get(app_js))
        .route("/assets/app.css", get(app_css))
        .route("/healthz", get(healthz))
        .nest("/api", api_routes)
        .layer(middleware::from_fn(api::security_headers))
        .with_state(state);

    let listener = match tokio::net::TcpListener::bind(bind).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("FEHLER: Kann nicht auf {bind} lauschen: {e}");
            std::process::exit(1);
        }
    };
    tracing::info!("Weboberfläche läuft auf http://{bind}");
    if let Err(e) = axum::serve(listener, app).with_graceful_shutdown(shutdown_signal()).await {
        eprintln!("FEHLER: {e}");
        std::process::exit(1);
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
