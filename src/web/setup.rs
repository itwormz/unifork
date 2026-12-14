use std::{
    io::Write,
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use axum::{
    Form, Json, Router,
    body::{Body, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify};

use super::{Error, Listen, auth, listen::TlsListener};
use crate::driver::{
    RouterDriver,
    unifi::{Config, Fingerprint, UniFi},
};

const FILE: &str = "controller-setup.json";
const BODY_LIMIT: usize = 16 * 1024;
const BODY_DEADLINE: Duration = Duration::from_secs(10);

pub(super) async fn bounded_request(request: Request, next: Next) -> Response {
    let (parts, body) = request.into_parts();
    match tokio::time::timeout(BODY_DEADLINE, to_bytes(body, BODY_LIMIT)).await {
        Ok(Ok(bytes)) => {
            next.run(Request::from_parts(parts, Body::from(bytes)))
                .await
        }
        Ok(Err(error))
            if std::error::Error::source(&error)
                .is_some_and(|cause| cause.is::<http_body_util::LengthLimitError>()) =>
        {
            StatusCode::PAYLOAD_TOO_LARGE.into_response()
        }
        Ok(Err(_)) => StatusCode::BAD_REQUEST.into_response(),
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Settings {
    url: String,
    site: String,
    api_key: String,
    fingerprint: Option<String>,
    password_hash: String,
}

impl Settings {
    pub fn load(dir: &Path) -> Result<Option<Self>, Error> {
        match std::fs::read(dir.join(FILE)) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn connect(&self, ca: Option<&[u8]>) -> Result<UniFi, Error> {
        let config = Config::new(&self.url, &self.site, &self.api_key)?;
        let fingerprint = self
            .fingerprint
            .as_deref()
            .map(Fingerprint::parse)
            .transpose()?;
        UniFi::connect_with_trust(config, ca, fingerprint)
    }

    pub fn auth(&self, dir: &Path, listen: &Listen) -> Result<super::Auth, Error> {
        auth::Auth::configure(
            None,
            Some(self.password_hash.clone()),
            dir,
            listen.secure_cookies(),
        )
    }

    fn save(&self, dir: &Path) -> Result<(), Error> {
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, self)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist_noclobber(dir.join(FILE))?;
        Ok(())
    }
}

struct Setup {
    dir: PathBuf,
    ca: Option<Vec<u8>>,
    submission: Mutex<()>,
    complete: Notify,
}

pub async fn run(
    dir: &Path,
    ca: Option<Vec<u8>>,
    tcp: Arc<tokio::net::TcpListener>,
) -> Result<Settings, Error> {
    let listen = Listen::from_env()?;
    let tls = listen
        .server_config(dir)?
        .ok_or("First-run setup requires UniFork HTTPS")?;
    let state = Arc::new(Setup {
        dir: dir.into(),
        ca,
        submission: Mutex::new(()),
        complete: Notify::new(),
    });
    let listener = TlsListener::new(tcp, tls)?;
    let router = Router::new()
        .route("/", get(|| async { Redirect::to("/setup") }))
        .route("/healthz", get(|| async { "setup" }))
        .route("/setup", get(page).post(submit))
        .route("/setup/gateway", get(gateway))
        .route("/setup/tokens.css", get(tokens))
        .route(
            "/assets/brand/unifork/logo.svg",
            get(|| async { super::brand_asset("logo.svg") }),
        )
        .layer(middleware::from_fn(bounded_request))
        .with_state(state.clone());
    axum::serve(listener, router)
        .with_graceful_shutdown(async move { state.complete.notified().await })
        .await?;
    Settings::load(dir)?.ok_or_else(|| "First-run setup did not save its configuration".into())
}

fn default_gateway(routes: &str) -> Option<Ipv4Addr> {
    routes
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            let [_, "00000000", gateway, flags, _, _, metric, "00000000", ..] = fields.as_slice()
            else {
                return None;
            };
            let flags = u32::from_str_radix(flags, 16).ok()?;
            let gateway = u32::from_str_radix(gateway, 16).ok()?;
            (flags & 3 == 3 && gateway != 0)
                .then(|| {
                    (
                        metric.parse::<u32>().ok(),
                        Ipv4Addr::from(gateway.to_le_bytes()),
                    )
                })
                .and_then(|(metric, gateway)| Some((metric?, gateway)))
        })
        .min_by_key(|(metric, _)| *metric)
        .map(|(_, gateway)| gateway)
}

#[derive(Serialize)]
struct Gateway {
    address: Ipv4Addr,
    reachable: bool,
    fingerprint: Option<String>,
}

async fn gateway(State(state): State<Arc<Setup>>) -> impl IntoResponse {
    let routes = tokio::fs::read_to_string("/proc/net/route")
        .await
        .unwrap_or_default();
    let Some(address) = default_gateway(&routes) else {
        return ([(header::CACHE_CONTROL, "no-store")], Json(None));
    };
    let url = Url::parse(&format!("https://{address}")).expect("IPv4 HTTPS origin");
    let probe = UniFi::probe(&url, state.ca.as_deref()).await;
    let reachable = probe.is_ok();
    let fingerprint = probe.ok().flatten().map(|value| value.to_string());
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(Some(Gateway {
            address,
            reachable,
            fingerprint,
        })),
    )
}

fn controller_url(input: &str) -> String {
    let input = input.trim();
    if input.contains("://") {
        input.into()
    } else if let Ok(IpAddr::V6(address)) = input.parse() {
        format!("https://[{address}]")
    } else {
        format!("https://{input}")
    }
}

pub(super) async fn tokens() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../../ui/src/styles/tokens.css"),
    )
}

async fn page() -> Response {
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::X_FRAME_OPTIONS, "DENY"),
        ],
        Html(include_str!("setup.html")),
    )
        .into_response()
}

#[derive(Deserialize)]
struct Submission {
    action: Action,
    url: String,
    api_key: String,
    fingerprint: String,
    password: String,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Check,
    Save,
}

async fn submit(
    State(state): State<Arc<Setup>>,
    headers: HeaderMap,
    Form(form): Form<Submission>,
) -> impl IntoResponse {
    let respond = |status, message: String| {
        (status, [(header::CACHE_CONTROL, "no-store")], message).into_response()
    };
    if !auth::same_site(&headers) {
        return respond(
            StatusCode::FORBIDDEN,
            "Open setup directly on this UniFork instance.".into(),
        );
    }
    let Ok(_submission) = state.submission.try_lock() else {
        return respond(
            StatusCode::CONFLICT,
            "A connection check is already running.".into(),
        );
    };
    if state.dir.join(FILE).exists() {
        return respond(StatusCode::CONFLICT, "Setup is already complete.".into());
    }
    let fingerprint = form.fingerprint.trim();
    let mut settings = Settings {
        url: controller_url(&form.url),
        site: "default".into(),
        api_key: form.api_key.trim().into(),
        fingerprint: (!fingerprint.is_empty()).then(|| fingerprint.into()),
        password_hash: String::new(),
    };
    let router = match settings.connect(state.ca.as_deref()) {
        Ok(router) => router,
        Err(_) => return respond(StatusCode::BAD_REQUEST,
            "Enter a UniFi IP address or HTTPS URL, a valid API key, and a valid certificate fingerprint if required.".into()),
    };
    if settings.fingerprint.is_none() {
        let url = Url::parse(&settings.url).expect("validated HTTPS origin");
        match UniFi::probe(&url, state.ca.as_deref()).await {
            Ok(Some(fingerprint)) => {
                let mut response = respond(
                    StatusCode::CONFLICT,
                    "Confirm the detected certificate, then check the connection again.".into(),
                );
                response.headers_mut().insert(
                    "x-unifork-fingerprint",
                    fingerprint
                        .to_string()
                        .parse()
                        .expect("hex fingerprint header"),
                );
                return response;
            }
            Ok(None) => {}
            Err(_) => return respond(
                StatusCode::BAD_GATEWAY,
                "Could not reach UniFi over HTTPS. Check the address and firewall, then try again."
                    .into(),
            ),
        }
    }
    if let Err(error) = router.read_state().await {
        let detail = error.to_string();
        let message = if detail.contains("HTTP 401") || detail.contains("HTTP 403") {
            "UniFi rejected the API key. Check that the key belongs to this console and has access."
        } else if detail.contains("fingerprint") {
            "The certificate changed or the fingerprint is incorrect. Clear it to detect the current certificate."
        } else if detail.contains("HTTP 404") || detail.contains("unexpected UniFi response") {
            "This address did not return the UniFi Network API. Check the console address."
        } else {
            "Could not read the UniFi router. Check the network and firewall, then try again."
        };
        return respond(StatusCode::BAD_GATEWAY, message.into());
    }
    if form.action == Action::Check {
        return respond(
            StatusCode::OK,
            "Connected to UniFi. You can save the settings.".into(),
        );
    }
    if !(12..=4096).contains(&form.password.len()) {
        return respond(
            StatusCode::BAD_REQUEST,
            "Use a password of 12 to 4096 bytes.".into(),
        );
    }
    let Ok(Ok(hash)) = tokio::task::spawn_blocking(move || auth::hash(&form.password)).await else {
        return respond(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not hash the password.".into(),
        );
    };
    settings.password_hash = hash;
    if let Err(error) = settings.save(&state.dir) {
        eprintln!("UniFork setup could not save configuration: {error}");
        return respond(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not save the configuration.".into(),
        );
    }
    state.complete.notify_one();
    respond(
        StatusCode::OK,
        "Setup complete. Open the sign-in page.".into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    #[tokio::test(start_paused = true)]
    async fn onboarding_does_not_wait_forever_for_an_incomplete_body() {
        let router = Router::new()
            .route("/", get(|| async { StatusCode::OK }))
            .layer(middleware::from_fn(bounded_request));
        let body = Body::from_stream(futures_util::stream::pending::<
            Result<bytes::Bytes, std::io::Error>,
        >());
        let response = router
            .oneshot(Request::builder().uri("/").body(body).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
    }

    #[test]
    fn setup_normalizes_controller_addresses() {
        assert_eq!(controller_url(" 192.0.2.1:8443 "), "https://192.0.2.1:8443");
        assert_eq!(controller_url("2001:db8::1"), "https://[2001:db8::1]");
        assert_eq!(
            controller_url("https://console.test"),
            "https://console.test"
        );
    }

    #[test]
    fn setup_suggests_the_lowest_metric_active_default_gateway() {
        let routes = [
            "Iface Destination Gateway Flags RefCnt Use Metric Mask",
            "eth0 00000000 010200C0 0003 0 0 100 00000000",
            "eth1 00000000 020200C0 0003 0 0 50 00000000",
            "eth2 00000000 030200C0 0002 0 0 1 00000000",
            "eth3 000200C0 040200C0 0003 0 0 5 00FFFFFF",
        ]
        .join("\n");
        assert_eq!(default_gateway(&routes), Some(Ipv4Addr::new(192, 0, 2, 2)));
        assert_eq!(default_gateway(""), None);
    }

    #[test]
    fn setup_credentials_are_private_and_can_only_be_saved_once() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Settings::load(dir.path()).unwrap().is_none());
        let mut settings = Settings {
            url: "https://example.test".into(),
            site: "default".into(),
            api_key: "test-key".into(),
            fingerprint: None,
            password_hash: "test-hash".into(),
        };
        settings.save(dir.path()).unwrap();
        settings.api_key = "replacement".into();
        assert!(settings.save(dir.path()).is_err());
        let saved = Settings::load(dir.path()).unwrap().unwrap();
        assert_eq!(saved.api_key, "test-key");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = dir
                .path()
                .join(FILE)
                .metadata()
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
