use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::{
    Form, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};

use super::{Auth, Error, Listen, auth, listen::TlsListener, setup};
use crate::driver::{
    RouterDriver,
    unifi::{Config, Fingerprint, UniFi},
};

const PIN_FILE: &str = "controller-trust.json";

#[derive(Deserialize, Serialize)]
struct Trust {
    origin: String,
    fingerprint: String,
}

pub fn saved_fingerprint(dir: &Path, config: &Config) -> Result<Option<Fingerprint>, Error> {
    let bytes = match std::fs::read(dir.join(PIN_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let trust: Trust = serde_json::from_slice(&bytes)?;
    if trust.origin != config.url().origin().ascii_serialization() {
        return Ok(None);
    }
    Ok(Some(Fingerprint::parse(&trust.fingerprint)?))
}

struct Access {
    auth: Auth,
    config: Config,
    fingerprint: Fingerprint,
    dir: PathBuf,
    ongoing: Mutex<()>,
    complete: Notify,
}

pub async fn run(
    dir: &Path,
    config: Config,
    fingerprint: Fingerprint,
    tcp: Arc<tokio::net::TcpListener>,
) -> Result<(), Error> {
    let listen = Listen::from_env()?;
    let tls = listen
        .server_config(dir)?
        .ok_or("Controller configuration requires UniFork HTTPS")?;
    let state = Arc::new(Access {
        auth: Auth::from_env(dir, listen.secure_cookies())?,
        config,
        fingerprint,
        dir: dir.into(),
        ongoing: Mutex::new(()),
        complete: Notify::new(),
    });
    let server = Router::new()
        .route("/", get(page).post(submit))
        .route(
            "/healthz",
            get(|| async { "controller configuration required" }),
        )
        .route(
            "/login",
            get(|| async { auth::login_page(false) }).post(login),
        )
        .route("/setup/tokens.css", get(setup::tokens))
        .route(
            "/assets/brand/unifork/logo.svg",
            get(|| async { super::brand_asset("logo.svg") }),
        )
        .layer(middleware::from_fn(setup::bounded_request))
        .with_state(state.clone());
    axum::serve(TlsListener::new(tcp, tls)?, server)
        .with_graceful_shutdown(async move { state.complete.notified().await })
        .await?;
    Ok(())
}

async fn login(
    State(state): State<Arc<Access>>,
    headers: HeaderMap,
    Form(credentials): Form<auth::Credentials>,
) -> Response {
    auth::authenticate(&state.auth, &headers, credentials).await
}

async fn page(State(state): State<Arc<Access>>, headers: HeaderMap) -> Response {
    if !state.auth.authorized(&headers) {
        return Redirect::to("/login").into_response();
    }
    let origin = state.config.url().origin().ascii_serialization();
    let fingerprint = state.fingerprint;
    document(&format!(
        "<form method=\"post\"><h1>Confirm controller certificate</h1><p>{origin}</p><p>Verify this fingerprint against your UniFi console, then confirm.</p><pre>{fingerprint}</pre><button>Trust and connect</button></form>"
    ))
}

fn document(content: &str) -> Response {
    let page = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>UniFork · Controller connection</title><link rel="stylesheet" href="/setup/tokens.css">
        <style>main{{max-width:440px;margin:9vh auto;padding:20px}}img{{width:148px;margin-bottom:12px}}section{{padding:20px;background:var(--card);border:1px solid var(--line);border-radius:var(--board-radius)}}h1{{font-size:18px;margin:0}}pre{{white-space:pre-wrap;overflow-wrap:anywhere}}label{{display:grid;gap:6px;color:var(--muted)}}input,button{{height:32px;padding:0 10px;border:0;border-radius:4px;font:inherit}}input{{background:var(--field);color:var(--text);margin-bottom:12px}}button{{background:var(--accent);color:var(--on-accent);cursor:pointer}}a{{color:var(--accent)}}</style>
        <main><img src="/assets/brand/unifork/logo.svg" alt="UniFork"><section>{content}</section></main></html>"#
    );
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(page),
    )
        .into_response()
}

async fn submit(State(state): State<Arc<Access>>, headers: HeaderMap) -> Response {
    if !auth::same_site(&headers) || !state.auth.authorized(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(_guard) = state.ongoing.try_lock() else {
        return StatusCode::CONFLICT.into_response();
    };
    if let Err(error) = complete(&state).await {
        eprintln!("UniFork controller setup: {error}");
        return document(
            "<p>Connection could not be verified or saved. Check the controller, access key, and service logs.</p><a href=\"/\">Try again</a>",
        );
    }
    state.complete.notify_one();
    document("<p>Controller connection verified.</p><a href=\"/\">Open UniFork</a>")
}

async fn complete(state: &Access) -> Result<(), Error> {
    UniFi::connect_with_trust(state.config.clone(), None, Some(state.fingerprint))?
        .read_state()
        .await?;
    let trust = Trust {
        origin: state.config.url().origin().ascii_serialization(),
        fingerprint: state.fingerprint.to_string(),
    };
    let mut file = tempfile::NamedTempFile::new_in(&state.dir)?;
    serde_json::to_writer(&mut file, &trust)?;
    file.as_file().sync_all()?;
    file.persist(state.dir.join(PIN_FILE))?;
    Ok(())
}
