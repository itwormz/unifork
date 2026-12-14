//! HTTP front end: login, the placeholder page and the JSON API v2.

mod about;
mod api;
mod auth;
mod backups;
pub mod controller_access;
mod listen;
mod plan_view;
mod session;
mod settings_transfer;
pub mod setup;
mod ui;
mod updates;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    middleware,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};

pub use auth::{Auth, hash_password};
pub use listen::Listen;

use crate::{
    core::{
        CoreError, Service, SyncReport,
        apply::ItemResult,
        events,
        reason::{self, Reason},
        refresh::{DueRun, RefreshOutcome},
    },
    driver::{RouterDriver, RouterState},
    fetch::Fetcher,
    model::{DestinationId, Level, Timestamp},
    store::{Repo, StoreError},
};

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Favicon and touch-icon links shared by every page.
const BRAND_HEAD: &str = r#"<link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48">
<link rel="icon" href="/assets/brand/unifork/favicon-32x32.png" type="image/png" sizes="32x32">
<link rel="icon" href="/assets/brand/unifork/favicon-16x16.png" type="image/png" sizes="16x16">
<link rel="icon" href="/assets/brand/unifork/favicon.svg" type="image/svg+xml" sizes="any">
<link rel="apple-touch-icon" href="/assets/brand/unifork/apple-touch-icon.png" sizes="180x180">"#;

/// Everything a request needs: the core over one router, and the admin login.
pub struct App<D: RouterDriver, F: Fetcher> {
    core: Service<D, F>,
    auth: Auth,
    runtime: about::RuntimeInfo,
    updates: updates::Updates,
    backup_upload: Arc<tokio::sync::Mutex<()>>,
    /// Restore takes exclusive access across complete requests and scheduler ticks.
    database_requests: Arc<tokio::sync::RwLock<()>>,
    /// The first-run import went through (or found data); never retried after.
    imported: AtomicBool,
}

impl<D: RouterDriver, F: Fetcher> App<D, F> {
    pub fn new(core: Service<D, F>, auth: Auth) -> App<D, F> {
        Self::with_install_method(core, auth, about::InstallMethod::current())
    }

    fn with_install_method(core: Service<D, F>, auth: Auth, install: about::InstallMethod) -> Self {
        let database_requests = Arc::default();
        App {
            updates: updates::Updates::offline(
                core.store().clone(),
                install,
                Arc::clone(&database_requests),
            ),
            core,
            auth,
            backup_upload: Arc::default(),
            database_requests,
            runtime: about::RuntimeInfo::new(install),
            imported: AtomicBool::new(false),
        }
    }

    pub fn core(&self) -> &Service<D, F> {
        &self.core
    }

    /// One draft edit, serialized with applies.
    pub async fn edit<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Repo) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, CoreError> {
        self.core.edit(f).await
    }

    pub async fn state(&self, now: Timestamp) -> Result<RouterState, CoreError> {
        self.core.state(now).await
    }

    /// Imports the router's rules into an empty store, until that succeeds once.
    pub async fn import(&self, now: Timestamp) -> Result<(), CoreError> {
        if self.imported.load(Ordering::Acquire) {
            return Ok(());
        }
        let report = self.core.import_if_empty(now).await?;
        if report.destinations > 0 {
            eprintln!(
                "import: {} groups, {} destinations ({} read-only)",
                report.groups, report.destinations, report.read_only
            );
        }
        self.imported.store(true, Ordering::Release);
        Ok(())
    }

    /// A `Cookie` header value with a valid session, for tests.
    #[cfg(feature = "fake-driver")]
    pub fn session_cookie(&self) -> String {
        self.auth.session_cookie()
    }
}

/// How often the scheduler looks for destinations to refresh.
const TICK: Duration = Duration::from_secs(30);

impl<D: RouterDriver, F: Fetcher> App<D, F> {
    /// Refreshes the due dynamic destinations every tick, once the first-run import is
    /// done. Runs a tick to the end before the next starts, and logs failures without
    /// ever stopping.
    async fn schedule(self: Arc<Self>) {
        let mut ticker = tokio::time::interval(TICK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            self.tick(clock()).await;
        }
    }

    /// One scheduler tick: the first-run import is retried (it is idempotent), and the
    /// refresh waits until it succeeds. Either way the router is read once to journal
    /// what changed, to switch VPN exits, to remove left check rules and to run the
    /// check due after a VPN import.
    pub async fn tick(&self, now: Timestamp) {
        let _request = self.database_requests.read().await;
        if let Err(error) = self.core.tick_backups(now).await {
            eprintln!("scheduled backup: {error}");
        }
        if let Err(error) = self.import(now).await {
            eprintln!("import: router unavailable, postponed: {error}");
            self.watch_router(now).await;
            return;
        }
        match self.core.refresh_due(now).await {
            Ok(run) => self.log_run(&run, now).await,
            Err(error) => eprintln!("refresh: {error}"),
        }
        self.watch_router(now).await;
    }

    async fn watch_router(&self, now: Timestamp) {
        if let Some(state) = self.core.observe(now).await {
            self.core.failover(now, &state).await;
            self.core.note_overlaps(now, &state).await;
            self.core.sweep_checks(&state).await;
            self.core.run_pending_checks(now, &state).await;
            // Last: it may take the write lock, which the steps above check against.
            self.core.note_drift(now, &state).await;
        }
    }
}

/// A sync that did not write the rule, as far as the journal tells it apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SyncProblem {
    /// The router refused the write, or could not be read.
    Failed,
    /// The rule is not what UniFork wrote last, or changed under the write.
    ChangedOnRouter,
}

impl SyncProblem {
    /// The problems one sync result carries; none when it went through or was
    /// held back for a reason the user already sees elsewhere.
    fn of(result: &Result<SyncReport, String>, id: DestinationId) -> BTreeSet<SyncProblem> {
        let mut problems = BTreeSet::new();
        match result {
            Err(reason) => {
                eprintln!("refresh: destination {}: sync failed: {reason}", id.0);
                problems.insert(SyncProblem::Failed);
            }
            Ok(report) => {
                for (_, item) in &report.items {
                    match item {
                        ItemResult::Failed(reason) => {
                            eprintln!("refresh: destination {}: sync failed: {reason}", id.0);
                            problems.insert(SyncProblem::Failed);
                        }
                        ItemResult::Conflict => {
                            problems.insert(SyncProblem::ChangedOnRouter);
                        }
                        ItemResult::Skipped(reasons)
                            if reasons.contains(&Reason::ChangedOnRouter) =>
                        {
                            problems.insert(SyncProblem::ChangedOnRouter);
                        }
                        // A hand edit of the addresses is journaled where
                        // UniFork asks about it (drift).
                        ItemResult::Applied | ItemResult::Skipped(_) => {}
                    }
                }
            }
        }
        problems
    }

    fn code(self) -> &'static str {
        match self {
            SyncProblem::Failed => "failed",
            SyncProblem::ChangedOnRouter => "changed_on_router",
        }
    }

    /// Fixed sentences only: driver text can quote URLs or addresses.
    fn event(self) -> (Level, String, BTreeMap<String, String>) {
        match self {
            SyncProblem::Failed => (
                Level::Error,
                "Sync failed".into(),
                events::variant(events::params(None, None), "sync_failed"),
            ),
            SyncProblem::ChangedOnRouter => (
                Level::Warn,
                "Sync skipped: the rule was changed on the router".into(),
                events::variant(reason_params(&Reason::ChangedOnRouter), "sync_changed"),
            ),
        }
    }
}

impl<D: RouterDriver, F: Fetcher> App<D, F> {
    /// One journal event per refresh that did not go through, and per sync
    /// problem of a destination once, until that destination syncs cleanly.
    /// Held reasons are fixed phrases with counts; the text of failures can quote
    /// URLs, domains or driver output, so only a fixed sentence is journaled for
    /// them (the raw text goes to stderr as before).
    async fn log_run(&self, run: &DueRun, now: Timestamp) {
        let mut events: Vec<(DestinationId, Level, String, BTreeMap<String, String>)> = Vec::new();
        let mut syncs: Vec<(DestinationId, &Result<SyncReport, String>)> = Vec::new();
        for (id, outcome) in &run.refreshed {
            match outcome {
                RefreshOutcome::Failed(reason) => {
                    eprintln!("refresh: destination {}: {reason}", id.0);
                    let params = events::variant(events::params(None, None), "refresh_failed");
                    events.push((*id, Level::Error, "Refresh failed".into(), params));
                }
                RefreshOutcome::Held(_, reason) => {
                    let text = format!("New addresses await confirmation: {reason}");
                    let params = events::variant(reason_params(reason), "held");
                    events.push((*id, Level::Warn, text, params));
                }
                RefreshOutcome::NewCurrent(_, result) => syncs.push((*id, result)),
                _ => {}
            }
        }
        syncs.extend(run.synced.iter().map(|(id, result)| (*id, result)));
        for (id, result) in syncs {
            let problems = SyncProblem::of(result, id);
            if problems.is_empty() && result.is_ok() {
                self.core.note_sync_clean(id);
            }
            for problem in problems {
                if self.core.note_sync_problem(id, problem.code()) {
                    let (level, text, params) = problem.event();
                    events.push((id, level, text, params));
                }
            }
        }
        for (id, level, text, params) in events {
            let object = format!("destination:{}", id.0);
            self.core
                .record(now, level, events::kind::SYNC, &object, params, text)
                .await;
        }
    }
}

/// A reason as event params: its text and its code for the UI.
fn reason_params(reason: &Reason) -> BTreeMap<String, String> {
    let text = reason.to_string();
    let mut params = events::params(None, Some(&text));
    params.insert(
        "codes".into(),
        reason::codes_json(std::slice::from_ref(reason)),
    );
    params
}

/// The wall clock as the core takes it.
fn clock() -> Timestamp {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Timestamp::try_from(seconds).unwrap_or(Timestamp::MAX)
}

/// Reads the listener and login settings from the environment, imports the
/// router's rules on first run and serves until the listener fails. An
/// unreachable router does not stop the start: the import is retried by
/// `GET /api/v2/model`. Keys and the self-signed certificate live in
/// `data_dir`.
pub async fn serve<D: RouterDriver, F: Fetcher>(
    core: Service<D, F>,
    data_dir: &std::path::Path,
    setup: Option<&setup::Settings>,
    tcp: Arc<tokio::net::TcpListener>,
) -> Result<(), Error> {
    let listen = Listen::from_env()?;
    let tls = listen.server_config(data_dir)?;
    let persistent = core.persistent();
    let method = about::InstallMethod::current();
    let auth = match setup {
        Some(settings) => settings.auth(data_dir, &listen)?,
        None => Auth::from_env(data_dir, listen.secure_cookies())?,
    };
    let mut app = App::with_install_method(core, auth, method);
    app.updates = updates::Updates::github(
        app.core().store().clone(),
        method,
        Arc::clone(&app.database_requests),
    )?;
    let app = Arc::new(app);

    if let Err(error) = app.import(clock()).await {
        eprintln!("router unavailable at start, import postponed: {error}");
    }
    if persistent {
        tokio::spawn(app.clone().schedule());
    }
    let updater = app.clone();
    tokio::spawn(async move { updater.updates.schedule().await });
    match tls {
        Some(config) => run(listen::TlsListener::new(tcp, config)?, app).await?,
        None => {
            run(
                Arc::try_unwrap(tcp).map_err(|_| "HTTP listener is shared")?,
                app,
            )
            .await?
        }
    }
    Err("update installed; restarting under systemd".into())
}

async fn run<L, D, F>(listener: L, app: Arc<App<D, F>>) -> std::io::Result<()>
where
    L: axum::serve::Listener,
    L::Addr: std::fmt::Debug,
    D: RouterDriver,
    F: Fetcher,
{
    let shutdown = app.clone();
    axum::serve(listener, router(app))
        .with_graceful_shutdown(async move { shutdown.updates.restart_requested().await })
        .await
}

pub fn router<D: RouterDriver, F: Fetcher>(app: Arc<App<D, F>>) -> Router {
    let api = api::routes::<D, F>()
        .merge(backups::routes::<D, F>())
        .merge(settings_transfer::routes::<D, F>())
        .route_layer(middleware::from_fn_with_state(
            app.clone(),
            api::guard::<D, F>,
        ));
    Router::new()
        .route("/", get(index::<D, F>))
        .route(
            "/login",
            get(|| async { auth::login_page(false) }).post(auth::login::<D, F>),
        )
        .route("/logout", post(auth::logout::<D, F>))
        .route("/favicon.ico", get(|| async { brand_asset("favicon.ico") }))
        .route(
            "/assets/brand/unifork/{file}",
            get(|Path(file): Path<String>| async move { brand_asset(&file) }),
        )
        .route("/ui/{*path}", get(ui::asset))
        .route("/healthz", get(|| async { "ok" }))
        .nest("/api/v2", api)
        .with_state(app)
}

/// The built interface, or a placeholder when it was not built.
async fn index<D: RouterDriver, F: Fetcher>(
    State(app): State<Arc<App<D, F>>>,
    headers: HeaderMap,
) -> Response {
    if !app.auth.authorized(&headers) {
        return Redirect::to("/login").into_response();
    }
    if let Some(page) = ui::index() {
        return page;
    }
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>UniFork</title>
{BRAND_HEAD}
<style>html{{color-scheme:dark}}body{{margin:0;background:#10141c;color:#e9eff8;font:16px system-ui}}main{{max-width:480px;margin:12vh auto;padding:24px}}a{{color:#8fb6ff}}button{{font:inherit;border:1px solid #47566e;border-radius:7px;padding:8px 12px;color:inherit;background:#1b2330;cursor:pointer}}</style>
<main><h1><img src="/assets/brand/unifork/logo.svg" width="208" height="68" alt="UniFork"></h1><p>The interface is not built into this binary.</p><p>Data: <a href="/api/v2/model">/api/v2/model</a></p><form action="/logout" method="post"><button>Sign out</button></form></main></html>"#
    );
    ([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response()
}

fn brand_asset(file: &str) -> Response {
    let (content_type, bytes): (&str, &[u8]) = match file {
        "logo.svg" => (
            "image/svg+xml",
            include_bytes!("../../assets/brand/unifork/logo.svg"),
        ),
        "favicon.svg" => (
            "image/svg+xml",
            include_bytes!("../../assets/brand/unifork/favicon.svg"),
        ),
        "favicon.ico" => (
            "image/vnd.microsoft.icon",
            include_bytes!("../../assets/brand/unifork/favicon.ico"),
        ),
        "favicon-16x16.png" => (
            "image/png",
            include_bytes!("../../assets/brand/unifork/favicon-16x16.png"),
        ),
        "favicon-32x32.png" => (
            "image/png",
            include_bytes!("../../assets/brand/unifork/favicon-32x32.png"),
        ),
        "apple-touch-icon.png" => (
            "image/png",
            include_bytes!("../../assets/brand/unifork/apple-touch-icon.png"),
        ),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        driver::{RouterState, fake::FakeDriver},
        fetch::fake::FakeFetcher,
        store::Store,
    };

    const NOW: Timestamp = 1_800_000_000;
    const HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHRzb21lc2FsdA$Ql6Ky/Va8B5sDJnEMbDBzYzsOVQ8E3hVxLjL5wq0x2Y";

    fn app() -> App<FakeDriver, FakeFetcher> {
        let driver = FakeDriver::new(RouterState {
            networks: Vec::new(),
            clients: Vec::new(),
            exits: Vec::new(),
            rules: Vec::new(),
        });
        let core = Service::new(driver, FakeFetcher::new(), Store::open_memory());
        App::new(
            core,
            Auth::new("admin", HASH, &"k".repeat(32), true).unwrap(),
        )
    }

    fn run(d: DestinationId, result: Result<SyncReport, String>) -> DueRun {
        DueRun {
            refreshed: Vec::new(),
            synced: vec![(d, result)],
        }
    }

    fn report(result: ItemResult) -> Result<SyncReport, String> {
        Ok(SyncReport {
            items: vec![(DestinationId(1), result)],
        })
    }

    async fn texts(app: &App<FakeDriver, FakeFetcher>) -> Vec<String> {
        let mut events = app.core().events(None, 100).await.unwrap();
        events.reverse();
        events.into_iter().map(|e| e.text).collect()
    }

    /// The scheduler retries a failing sync every tick: one event per destination
    /// and reason until the destination syncs cleanly.
    #[tokio::test]
    async fn repeated_sync_problems_are_journaled_once_until_a_success() {
        let app = app();
        let d = DestinationId(1);
        let refused = || report(ItemResult::Failed("PRIVATE-TEXT 192.0.2.7".into()));
        let changed = || report(ItemResult::Conflict);

        for tick in 0..3 {
            app.log_run(&run(d, refused()), NOW + tick).await;
            app.log_run(&run(d, changed()), NOW + tick).await;
            app.log_run(&run(d, Err("outer".into())), NOW + tick).await;
        }
        let first = texts(&app).await;
        assert_eq!(first.len(), 2, "{first:?}");
        assert!(first[0].starts_with("Sync failed"));
        assert!(first[1].contains("rule was changed"));
        assert!(!format!("{first:?}").contains("PRIVATE-TEXT"));

        // Another destination has its own events.
        let other = DestinationId(2);
        app.log_run(&run(other, refused()), NOW).await;
        assert_eq!(texts(&app).await.len(), 3);

        app.log_run(&run(d, report(ItemResult::Applied)), NOW).await;
        app.log_run(&run(d, refused()), NOW).await;
        assert_eq!(texts(&app).await.len(), 4);
    }

    /// A refresh that did not go through is journaled with a fixed sentence; a
    /// held one carries its reason's code for the UI.
    #[tokio::test]
    async fn failed_and_held_refreshes_are_journaled() {
        let app = app();
        let held = Reason::TooManyAddresses { count: 3, max: 2 };
        let run = DueRun {
            refreshed: vec![
                (
                    DestinationId(1),
                    RefreshOutcome::Failed("PRIVATE-TEXT".into()),
                ),
                (
                    DestinationId(2),
                    RefreshOutcome::Held(crate::model::ResolutionId(7), held.clone()),
                ),
            ],
            synced: Vec::new(),
        };

        app.log_run(&run, NOW).await;

        let mut events = app.core().events(None, 10).await.unwrap();
        events.reverse();
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(events[0].object, "destination:1");
        assert_eq!(events[0].text, "Refresh failed");
        assert_eq!(events[0].params["variant"], "refresh_failed");
        assert!(!format!("{:?}", events[0]).contains("PRIVATE-TEXT"));
        assert_eq!(events[1].object, "destination:2");
        assert_eq!(events[1].level, Level::Warn);
        assert_eq!(events[1].params["variant"], "held");
        assert_eq!(
            events[1].text,
            format!("New addresses await confirmation: {held}")
        );
        let codes: serde_json::Value = serde_json::from_str(&events[1].params["codes"]).unwrap();
        assert_eq!(codes[0]["code"], held.code().0);
    }

    /// A rule edited outside is journaled by the drift watch, not per sync.
    #[tokio::test]
    async fn a_sync_held_by_a_hand_edit_is_left_to_drift() {
        let app = app();
        let d = DestinationId(1);
        let skipped = report(ItemResult::Skipped(vec![Reason::HandEdit]));
        app.log_run(&run(d, skipped), NOW).await;
        assert_eq!(texts(&app).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_sync_skipped_over_another_router_change_is_journaled() {
        let app = app();
        let d = DestinationId(1);
        let skipped = report(ItemResult::Skipped(vec![Reason::ChangedOnRouter]));
        app.log_run(&run(d, skipped), NOW).await;
        assert_eq!(
            texts(&app).await,
            ["Sync skipped: the rule was changed on the router"]
        );
    }
}
