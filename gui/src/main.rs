//! Weboberfläche für den FreeSWITCH-Teams-SBC.
//!
//! Spricht über den Event Socket (127.0.0.1:8021) mit FreeSWITCH, zeigt Status,
//! Gateways, Gespräche und Log und verwaltet ausgewählte Einstellungen.
//! Anmeldung ausschliesslich über Microsoft Entra ID mit MFA.

mod alert;
mod api;
mod auth;
mod cdr;
mod cluster;
mod config;
mod esl;
mod graph;
mod logs;
mod media;
mod oidc;
mod recorder;
mod settings;
mod sound;
mod version;

use std::sync::Arc;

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
const I18N_JS: &str = include_str!("../web/i18n.js");
const APP_CSS: &str = include_str!("../web/app.css");
const LOGO_SVG: &str = include_str!("../web/logo.svg");
const FONT_400: &[u8] = include_bytes!("../web/fonts/sora-latin-400-normal.woff2");
const FONT_600: &[u8] = include_bytes!("../web/fonts/sora-latin-600-normal.woff2");
const FONT_700: &[u8] = include_bytes!("../web/fonts/sora-latin-700-normal.woff2");

async fn index() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        INDEX_HTML,
    )
}

async fn app_js() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        APP_JS,
    )
}

async fn i18n_js() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        I18N_JS,
    )
}

async fn app_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], APP_CSS)
}

async fn logo() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/svg+xml"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        LOGO_SVG,
    )
}

fn font(bytes: &'static [u8]) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CACHE_CONTROL, "public, max-age=604800"),
        ],
        bytes,
    )
}

async fn healthz() -> String {
    format!("ok {}", version::VERSION)
}

#[tokio::main]
async fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("version") => {
            println!(
                "sbc-gui {} ({}) {}",
                version::VERSION,
                version::COMMIT,
                version::BUILD_DATE
            );
            return;
        }
        // Für den Docker-Healthcheck (das Image enthält keine Shell und kein curl)
        Some("healthcheck") => std::process::exit(healthcheck()),
        _ => {}
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("GUI_LOG")
                .unwrap_or_else(|_| "sbc_gui=info".into()),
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

    let entra = match load_entra(&cfg) {
        Ok(e) => Arc::new(e),
        Err(e) => {
            eprintln!("FEHLER: {e}");
            std::process::exit(1);
        }
    };
    tracing::info!(
        "Version {} ({}) – Anmeldung über Entra ID, Rücksprung-URL: {}",
        version::VERSION,
        version::COMMIT,
        entra.redirect_uri
    );
    tracing::info!(
        "Zertifikat der App: {} – SHA-1 {}",
        entra.cert.subject,
        entra.cert.sha1
    );
    spawn_cert_watch(entra.cert.clone());

    let logs = logs::LogHub::new();
    logs.spawn(cfg.clone());

    let media = media::MediaMonitor::new();
    media.spawn(cfg.clone());

    let cdr = cdr::CdrStore::new(&cfg);
    cdr.spawn(cfg.clone(), media.clone());

    let graph = graph::Graph::new(entra.clone());
    graph::spawn_directory(graph.clone(), cfg.clone());

    alert::spawn(
        cdr.clone(),
        graph.clone(),
        cfg.settings_file.clone(),
        cfg.sbc_fqdn.clone(),
    );

    let recorder = recorder::Uploader::new(&cfg, graph.clone());
    recorder.spawn(cdr.clone());

    let bind = cfg.bind;
    let cluster_cfg = cfg.cluster.clone();
    let cluster = cluster_cfg.as_ref().map(|c| {
        tracing::info!(
            "Hochverfügbarkeit: dieser Knoten ist {} ({})",
            c.name,
            match c.role {
                cluster::NodeRole::Primary => "Primärknoten",
                cluster::NodeRole::Secondary => "Sekundärknoten",
            }
        );
        Arc::new(cluster::Cluster::new(
            c.role,
            c.name.clone(),
            c.peer_url.clone(),
            &c.key,
            c.no_sync.clone(),
        ))
    });
    let state = Arc::new(api::AppState {
        cfg,
        logs,
        cdr,
        recorder,
        media,
        cluster,
        entra,
        graph: graph.clone(),
        shutdown_requested: Mutex::new(None),
        revoked: Mutex::new(std::collections::HashMap::new()),
    });

    let api_routes = Router::new()
        .route("/me", get(api::me))
        .route("/version", get(api::version))
        .route("/status", get(api::status))
        .route("/calls", get(api::calls))
        .route("/calls/{uuid}/hangup", post(api::hangup))
        .route(
            "/sounds/{kind}",
            get(api::sound_info)
                .post(api::sound_upload)
                .delete(api::sound_delete)
                .layer(axum::extract::DefaultBodyLimit::max(sound::MAX_UPLOAD)),
        )
        .route("/sounds/{kind}/{variant}", get(api::sound_audio))
        .route("/actions/{name}", post(api::action))
        .route("/history", get(api::history))
        .route("/recordings/{uuid}", get(api::recording_audio))
        .route("/logs", get(api::logs))
        .route("/logs/stream", get(api::logs_stream))
        .route(
            "/settings",
            get(api::get_settings)
                .put(api::put_settings)
                .delete(api::reset_settings),
        )
        .route("/apply", post(api::apply))
        .route("/cluster/sync", post(api::sync_now))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            api::require_auth,
        ));

    let app = Router::new()
        .route("/", get(index))
        .route("/login", get(index))
        .route("/assets/app.js", get(app_js))
        .route("/assets/i18n.js", get(i18n_js))
        .route("/assets/app.css", get(app_css))
        .route("/assets/logo.svg", get(logo))
        .route("/favicon.svg", get(logo))
        .route(
            "/assets/fonts/sora-400.woff2",
            get(|| async { font(FONT_400) }),
        )
        .route(
            "/assets/fonts/sora-600.woff2",
            get(|| async { font(FONT_600) }),
        )
        .route(
            "/assets/fonts/sora-700.woff2",
            get(|| async { font(FONT_700) }),
        )
        .route("/healthz", get(healthz))
        .route("/auth/login", get(api::auth_login))
        .route("/auth/callback", get(api::auth_callback))
        .route("/auth/logout", post(api::auth_logout))
        .nest("/api", api_routes)
        .layer(middleware::from_fn(api::security_headers))
        .with_state(state.clone());

    // Knoten-Schnittstelle auf eigener Adresse (nur für den anderen SBC freigeben)
    if let Some(cbind) = cluster_cfg.as_ref().and_then(|c| c.bind) {
        let capp = Router::new()
            .route("/cluster/{op}", post(api::cluster_endpoint))
            .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024))
            .with_state(state.clone());
        match tokio::net::TcpListener::bind(cbind).await {
            Ok(l) => {
                tracing::info!("Knoten-Schnittstelle läuft auf {cbind}");
                tokio::spawn(async move {
                    if let Err(e) = axum::serve(l, capp).await {
                        tracing::error!("Knoten-Schnittstelle: {e}");
                    }
                });
            }
            Err(e) => {
                eprintln!("FEHLER: Kann nicht auf {cbind} lauschen (CLUSTER_BIND): {e}");
                std::process::exit(1);
            }
        }
    }

    let listener = match tokio::net::TcpListener::bind(bind).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("FEHLER: Kann nicht auf {bind} lauschen: {e}");
            std::process::exit(1);
        }
    };
    tracing::info!("Weboberfläche läuft auf http://{bind}");
    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
    {
        eprintln!("FEHLER: {e}");
        std::process::exit(1);
    }
}

fn healthcheck() -> i32 {
    use std::io::{Read, Write};
    let bind = std::env::var("GUI_BIND").unwrap_or_else(|_| "127.0.0.1:8088".into());
    let addr = bind.replace("0.0.0.0", "127.0.0.1");
    let Ok(mut s) = std::net::TcpStream::connect(&addr) else {
        return 1;
    };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
    if s.write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .is_err()
    {
        return 1;
    }
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    if buf.starts_with("HTTP/1.0 200") || buf.starts_with("HTTP/1.1 200") {
        0
    } else {
        1
    }
}

fn load_entra(cfg: &config::Config) -> Result<oidc::Entra, String> {
    let pem = std::fs::read_to_string(&cfg.entra_cert_file).map_err(|e| {
        format!(
            "Zertifikat {} nicht lesbar: {e} (erzeugen mit scripts/gui-cert.sh)",
            cfg.entra_cert_file.display()
        )
    })?;
    oidc::Entra::new(
        cfg.entra_tenant_id.clone(),
        cfg.entra_client_id.clone(),
        cfg.public_url.clone(),
        &pem,
    )
}

/// Tägliche Warnung im Log, wenn das Zertifikat der App bald abläuft.
fn spawn_cert_watch(cert: oidc::CertInfo) {
    tokio::spawn(async move {
        loop {
            let days = cert.days_left();
            if days < 0 {
                tracing::error!("Zertifikat der App ist abgelaufen – Anmeldung nicht mehr möglich. Siehe README «Zertifikat erneuern».");
            } else if days <= 30 {
                tracing::warn!("Zertifikat der App läuft in {days} Tagen ab (SHA-1 {}). Siehe README «Zertifikat erneuern».", cert.sha1);
            }
            tokio::time::sleep(std::time::Duration::from_secs(24 * 3600)).await;
        }
    });
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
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
