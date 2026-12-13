//! The harness the API v2 test crates share: a fake router with two rules,
//! a store, a session.

// Each test crate uses its own part of the harness.
#![allow(dead_code)]

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use serde_json::Value;
use tower::ServiceExt;
use unifork::{
    core::Service,
    driver::{
        ExitKind, ExitStatus, RouterExit, RouterNetwork, RouterRule, RouterState, RuleTarget,
        fake::FakeDriver,
    },
    fetch::fake::FakeFetcher,
    model::{AddressValue, ExitId, Members, NetworkId, Ports, RuleId},
    store::Store,
    web::{App, Auth},
};

/// A synthetic test password and its Argon2id PHC hash.
pub const PASSWORD: &str = "correct horse battery staple";
pub const PASSWORD_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$F8X/PsMH/vjnAKl4dB58Hg$yhJExw6O/wYbldVvydXtZaVJfvS1aj2A1TA9lW3npc4";
pub const NOW: i64 = 1_700_000_000;

pub fn temp_db() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "unifork-api-v2-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("state.db")
}

pub fn rule(id: &str, name: &str, sources: Members, target: RuleTarget) -> RouterRule {
    RouterRule {
        id: Some(RuleId(id.into())),
        name: name.into(),
        enabled: true,
        kill_switch: false,
        sources,
        target,
        exit: ExitId("vpn1".into()),
        revision: String::new(),
    }
}

pub fn router_state() -> RouterState {
    RouterState {
        networks: vec![RouterNetwork {
            id: NetworkId("lan".into()),
            name: "LAN".into(),
            subnet: Some("192.0.2.0/24".into()),
            vlan: None,
            dhcp_dns: Vec::new(),
            local: true,
        }],
        clients: Vec::new(),
        exits: vec![
            RouterExit {
                id: ExitId("wan1".into()),
                name: "Internet".into(),
                kind: ExitKind::Wan,
                enabled: true,
                status: ExitStatus::Unknown,
                addresses: Vec::new(),
                peer: None,
                server: None,
            },
            RouterExit {
                id: ExitId("vpn1".into()),
                name: "Tunnel".into(),
                kind: ExitKind::WireGuard,
                enabled: true,
                status: ExitStatus::Connected,
                addresses: Vec::new(),
                peer: None,
                server: None,
            },
        ],
        rules: vec![
            rule(
                "r1",
                "Work",
                Members::some([NetworkId("lan".into())], []).unwrap(),
                RuleTarget::Addresses {
                    values: vec![AddressValue::parse("198.51.100.0/24").unwrap()],
                    ports: Ports::default(),
                },
            ),
            rule(
                "r2",
                "Sites",
                Members::All,
                RuleTarget::RouterDomains {
                    domains: vec!["example.com".into()],
                    ports: Ports::default(),
                },
            ),
        ],
    }
}

pub struct Harness {
    pub app: Arc<App<FakeDriver, FakeFetcher>>,
    pub router: Router,
    pub cookie: String,
}

impl Harness {
    pub async fn new(store: Store) -> Harness {
        Harness::with_fetcher(store, FakeFetcher::new()).await
    }

    pub async fn with_fetcher(store: Store, fetcher: FakeFetcher) -> Harness {
        Harness::with_router(store, fetcher, router_state()).await
    }

    pub async fn with_router(store: Store, fetcher: FakeFetcher, state: RouterState) -> Harness {
        let auth = Auth::new("admin", PASSWORD_HASH, &"k".repeat(32), true).unwrap();
        let service = Service::new(FakeDriver::new(state), fetcher, store);
        service.allow_test_ranges();
        let app = Arc::new(App::new(service, auth));
        app.import(NOW).await.unwrap();
        let cookie = app.session_cookie();
        Harness {
            router: unifork::web::router(app.clone()),
            app,
            cookie,
        }
    }

    pub async fn persistent() -> Harness {
        Harness::new(Store::open(&temp_db()).unwrap()).await
    }

    pub fn driver(&self) -> &FakeDriver {
        self.app.core().driver()
    }

    pub fn fetcher(&self) -> &FakeFetcher {
        self.app.core().fetcher()
    }

    /// Creates a destination and returns its id.
    pub async fn create_destination(&self, body: Value) -> i64 {
        let (status, body) = self
            .send(Method::POST, "/api/v2/destinations", Some(body))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_i64().unwrap()
    }

    pub async fn destination_entry(&self, id: i64) -> Value {
        let (_, model) = self.send(Method::GET, "/api/v2/model", None).await;
        model["destinations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["draft"]["Upsert"]["id"] == id || d["applied"]["id"] == id)
            .unwrap_or_else(|| panic!("no destination {id}"))
            .clone()
    }

    pub async fn versions(&self, id: i64) -> Vec<Value> {
        let (status, body) = self
            .send(
                Method::GET,
                &format!("/api/v2/destinations/{id}/versions"),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body.as_array().unwrap().clone()
    }

    pub async fn send(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        send(&self.router, method, uri, body, Some(&self.cookie)).await
    }

    /// `PUT /destinations/{id}/routing` with `body`.
    pub async fn routing(&self, id: i64, body: Value) -> (StatusCode, Value) {
        let uri = format!("/api/v2/destinations/{id}/routing");
        self.send(Method::PUT, &uri, Some(body)).await
    }

    pub async fn plan_ids(&self) -> Vec<String> {
        let (status, plan) = self.send(Method::GET, "/api/v2/plan", None).await;
        assert_eq!(status, StatusCode::OK, "{plan}");
        plan["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect()
    }
}

pub async fn send(
    router: &Router,
    method: Method,
    uri: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let request = match body {
        Some(body) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    (status, body)
}

/// The id of the group whose effective name is `name`.
pub fn group_id(model: &Value, name: &str) -> i64 {
    model["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| &g["applied"])
        .find(|g| g["name"] == name)
        .unwrap_or_else(|| panic!("no group {name}"))["id"]
        .as_i64()
        .unwrap()
}

/// The status and `Cache-Control` of the answer to `request`.
pub async fn cache_control(h: &Harness, request: Request<Body>) -> (StatusCode, Option<String>) {
    let response = h.router.clone().oneshot(request).await.unwrap();
    let cache = response
        .headers()
        .get(header::CACHE_CONTROL)
        .map(|v| v.to_str().unwrap().to_owned());
    (response.status(), cache)
}
