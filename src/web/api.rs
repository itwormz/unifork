//! JSON API v2: the model with its drafts, draft edits, the apply plan and
//! the exit actions that skip the plan.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
    sync::{Arc, atomic::Ordering},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, RawQuery, Request, State, rejection::JsonRejection},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    App,
    auth::same_site,
    clock,
    plan_view::{ApplyView, PlanView, RefreshView},
};
use crate::{
    core::{
        CoreError, destinations_in_group,
        overlap::{self, Overlap},
        plan::{DestinationEntry, EffectiveModel},
        refresh::is_stale,
        settings::refresh::load_settings,
        source::{SourceConfig, normalize_domain},
        sync::{self, HandEdit},
        validate_exit_order,
    },
    driver::{
        Capabilities, DriverError, ExitKind, NewVpn, RouterClient, RouterDriver, RouterExit,
        RouterNetwork,
    },
    fetch::{FetchError, Fetcher, check_list_url},
    model::{
        AddressEntry, AddressValue, Destination, DestinationId, DestinationKind, DomainMoved,
        Dropped, ExitId, ExitIpInfo, Group, GroupId, Mac, Members, ModelError, NetworkId, Origin,
        Ports, RefreshSettings, Resolution, ResolutionId, ResolutionStatus, Timestamp,
        validate_name,
    },
    store::{Draft, Entity, Repo, StoreError, Stored},
};

type AppState<D, F> = State<Arc<App<D, F>>>;

pub(super) fn routes<D: RouterDriver, F: Fetcher>() -> Router<Arc<App<D, F>>> {
    Router::new()
        .route("/about", get(about::<D, F>))
        .route(
            "/about/updates",
            get(update_status::<D, F>).put(set_updates::<D, F>),
        )
        .route("/about/updates/check", post(check_updates::<D, F>))
        .route(
            "/about/updates/automatic",
            put(set_automatic_updates::<D, F>),
        )
        .route("/about/updates/install", post(install_update::<D, F>))
        .route("/session", get(session::<D, F>))
        .route("/model", get(model::<D, F>))
        .route("/groups", post(create_group::<D, F>))
        .route(
            "/groups/{id}",
            put(update_group::<D, F>).delete(delete_group::<D, F>),
        )
        .route("/groups/{id}/revert", post(revert_group::<D, F>))
        .route("/destinations", post(create_destination::<D, F>))
        .route(
            "/destinations/{id}",
            put(update_destination::<D, F>).delete(delete_destination::<D, F>),
        )
        .route(
            "/destinations/{id}/revert",
            post(revert_destination::<D, F>),
        )
        .route("/destinations/{id}/routing", put(set_routing::<D, F>))
        .route("/destinations/preview", post(preview::<D, F>))
        .route("/destinations/{id}/refresh", post(refresh::<D, F>))
        .route(
            "/destinations/{id}/hand-edit/keep",
            post(keep_hand_edit::<D, F>),
        )
        .route(
            "/destinations/{id}/hand-edit/restore",
            post(restore_tracking::<D, F>),
        )
        .route("/destinations/{id}/versions", get(versions::<D, F>))
        .route("/destinations/{id}/versions/{vid}", get(version::<D, F>))
        .route(
            "/destinations/{id}/versions/{vid}/accept",
            post(accept_version::<D, F>),
        )
        .route(
            "/settings/refresh",
            get(refresh_settings::<D, F>).put(set_refresh_settings::<D, F>),
        )
        .route(
            "/settings/refresh/status",
            get(refresh_status::<D, F>).post(refresh_now::<D, F>),
        )
        .route(
            "/settings/router",
            get(router_settings::<D, F>).put(set_router_settings::<D, F>),
        )
        .route(
            "/exits",
            post(create_vpn::<D, F>).layer(DefaultBodyLimit::max(VPN_BODY_LIMIT)),
        )
        .route("/exits/{id}", delete(delete_vpn::<D, F>))
        .route("/exits/{id}/label", put(set_exit_label::<D, F>))
        .route("/exits/{id}/enabled", post(set_exit_enabled::<D, F>))
        .route("/exits/{id}/ip-check", post(check_exit_ip::<D, F>))
        .route("/router", get(router_info::<D, F>))
        .route("/router/check", post(router_check::<D, F>))
        .route("/plan", get(plan::<D, F>))
        .route("/plan/apply", post(apply::<D, F>))
        .route("/plan/discard", post(discard::<D, F>))
        .route("/events", get(events::<D, F>))
}

/// `POST /exits/{id}/enabled`, `POST /exits` and `POST /router/check` go
/// straight to the router, never to the store, so they need neither the
/// volume nor the import.
fn router_only(request: &Request) -> bool {
    let path = request.uri().path();
    let mut segments = path.rsplit('/');
    match segments.next() {
        Some("enabled") => segments.nth(1) == Some("exits"),
        Some("check") => segments.next() == Some("router"),
        Some("exits") => request.method() == Method::POST,
        _ => false,
    }
}

/// Session for every call; for changes also a same-site request, a
/// database that outlives the process and the first-run import done:
/// a change saved before it would keep the import from ever running.
/// Early answers are `no-store` like the rest.
pub(super) async fn guard<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    request: Request,
    next: Next,
) -> Response {
    let restore = request.method() == Method::POST
        && request.uri().path().starts_with("/backups/")
        && request.uri().path().ends_with("/restore");
    let _database_request = if restore {
        None
    } else {
        Some(app.database_requests.read().await)
    };
    let mut response = match refusal(&app, &request) {
        Some(response) => response,
        None => next.run(request).await,
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn refusal<D: RouterDriver, F: Fetcher>(app: &App<D, F>, request: &Request) -> Option<Response> {
    if !app.auth.authorized(request.headers()) {
        return Some(StatusCode::UNAUTHORIZED.into_response());
    }
    if request.method() == Method::GET {
        return None;
    }
    if !same_site(request.headers()) {
        return Some(StatusCode::FORBIDDEN.into_response());
    }
    if router_only(request)
        || matches!(
            request.uri().path(),
            "/about/updates"
                | "/about/updates/check"
                | "/about/updates/automatic"
                | "/about/updates/install"
        )
    {
        return None;
    }
    if !app.core().persistent() {
        return Some((StatusCode::SERVICE_UNAVAILABLE, "storage not configured").into_response());
    }
    if !request.uri().path().starts_with("/backups")
        && request.uri().path() != "/settings/backups"
        && !app.imported.load(Ordering::Acquire)
    {
        return Some(
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "router rules not imported yet",
            )
                .into_response(),
        );
    }
    None
}

pub(super) enum ApiError {
    Status(StatusCode, String),
    /// The entity is still used by these destinations (M6).
    InUse(Vec<DestinationId>),
    /// The router already carries drafts of these destinations.
    Diverged(Vec<DestinationId>),
    /// The router was written and UniFork did not save it.
    NotSaved(String),
}

fn invalid(message: impl ToString) -> ApiError {
    ApiError::Status(StatusCode::UNPROCESSABLE_ENTITY, message.to_string())
}

impl From<ModelError> for ApiError {
    fn from(e: ModelError) -> ApiError {
        invalid(e)
    }
}

impl From<FetchError> for ApiError {
    fn from(e: FetchError) -> ApiError {
        ApiError::Status(StatusCode::BAD_REQUEST, e.to_string())
    }
}

impl From<CoreError> for ApiError {
    fn from(e: CoreError) -> ApiError {
        let status = match e {
            CoreError::Diverged(ids) => return ApiError::Diverged(ids),
            CoreError::InUse(ids) => return ApiError::InUse(ids),
            CoreError::NotSaved(_) => {
                eprintln!("storage: {e}");
                return ApiError::NotSaved(e.to_string());
            }
            CoreError::Driver(DriverError::Unavailable(_)) => StatusCode::SERVICE_UNAVAILABLE,
            CoreError::Driver(DriverError::Conflict)
            | CoreError::OtherConfig
            | CoreError::NoHandEdit => StatusCode::CONFLICT,
            CoreError::Driver(DriverError::Rejected(_) | DriverError::Unsupported(_)) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            CoreError::Driver(DriverError::Unverified(_)) => StatusCode::BAD_GATEWAY,
            CoreError::Store(StoreError::NotFound(_)) => StatusCode::NOT_FOUND,
            CoreError::Store(StoreError::Invalid(_)) => StatusCode::UNPROCESSABLE_ENTITY,
            CoreError::Store(_) => {
                eprintln!("storage: {e}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        ApiError::Status(status, e.to_string())
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> ApiError {
        CoreError::Store(e).into()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::Status(status, message) => (status, message).into_response(),
            ApiError::InUse(ids) => (
                StatusCode::CONFLICT,
                Json(json!({"error": "used by destinations", "code": "in_use", "destinations": ids})),
            )
                .into_response(),
            ApiError::NotSaved(text) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": text, "code": "not_saved"})),
            )
                .into_response(),
            ApiError::Diverged(ids) => (
                StatusCode::CONFLICT,
                Json(json!({"error": "router differs from applied", "code": "diverged", "destinations": ids})),
            )
                .into_response(),
        }
    }
}

type ApiResult = Result<Response, ApiError>;

fn created(id: i64) -> Response {
    (StatusCode::CREATED, Json(json!({ "id": id }))).into_response()
}

fn saved(id: i64) -> Response {
    Json(json!({ "id": id })).into_response()
}

fn done() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Serialize)]
struct ModelView<'a> {
    groups: Vec<&'a Stored<Group>>,
    destinations: Vec<DestinationView<'a>>,
    exits: Vec<ExitView<'a>>,
    networks: &'a [RouterNetwork],
    clients: &'a [RouterClient],
    capabilities: Capabilities,
    /// Destinations that catch the same traffic for different exits, drafts applied.
    overlaps: Vec<Overlap>,
    /// Entities with a draft.
    pending: usize,
    persistent: bool,
}

/// A destination with its draft, address lists, `rule_id` and `active_exit`.
#[derive(Serialize)]
struct DestinationView<'a> {
    #[serde(flatten)]
    entry: &'a DestinationEntry,
    /// Only for a destination that has been refreshed.
    freshness: Option<Freshness>,
    /// Its tracked addresses were edited on the router and wait for a choice.
    hand_edit: Option<HandEdit>,
}

/// How current the addresses of a dynamic destination are.
#[derive(Serialize)]
struct Freshness {
    last_success: Option<Timestamp>,
    stale: bool,
    last_error: Option<String>,
    /// A version waits for confirmation.
    held: bool,
    domain_moved: Vec<DomainMoved>,
}

fn freshness_of(
    repo: &Repo,
    destination: &Destination,
    settings: &RefreshSettings,
    now: Timestamp,
) -> Result<Option<Freshness>, StoreError> {
    let Some(status) = repo.refresh_status(destination.id)? else {
        return Ok(None);
    };
    let held = match SourceConfig::of(destination) {
        Some(config) => {
            let hash = config.hash();
            repo.resolutions(destination.id)?
                .iter()
                .any(|v| v.config_hash == hash && matches!(v.status, ResolutionStatus::Held(_)))
        }
        None => false,
    };
    Ok(Some(Freshness {
        stale: is_stale(&status, settings, destination.kind, now),
        last_success: status.last_success,
        last_error: status.last_error,
        held,
        domain_moved: status.domain_moved,
    }))
}

#[derive(Serialize)]
struct ExitView<'a> {
    #[serde(flatten)]
    exit: &'a RouterExit,
    label: Option<String>,
    /// The last successful public IP check.
    ip_info: Option<ExitIpInfo>,
}

/// Reads the router (cached), completes the first-run import if it was
/// postponed, and returns the stored model next to the router's lists.
async fn model<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    let now = clock();
    let state = app.core().state(now).await?;
    app.import(now).await?;
    let exit_ids: Vec<ExitId> = state.exits.iter().map(|e| e.id.clone()).collect();
    let (model, per_exit, mut freshness, settings_pending) = app
        .core()
        .store()
        .read(move |repo| {
            let per_exit = exit_ids
                .iter()
                .map(|id| Ok((repo.exit_label(id)?, repo.exit_ip(id)?)))
                .collect::<Result<Vec<_>, StoreError>>()?;
            let model = EffectiveModel::load(repo)?;
            let settings = load_settings(repo)?;
            let mut freshness = BTreeMap::new();
            for (id, entry) in &model.destinations {
                if let Some(d) = entry.stored.effective() {
                    freshness.insert(*id, freshness_of(repo, d, &settings, now)?);
                }
            }
            Ok((
                model,
                per_exit,
                freshness,
                crate::core::settings::draft::pending(repo)?,
            ))
        })
        .await?;
    let pending = usize::from(settings_pending)
        + model.groups.values().filter(|s| s.draft.is_some()).count()
        + model
            .destinations
            .values()
            .filter(|e| e.stored.draft.is_some())
            .count();
    let mut hand_edits = sync::hand_edits(&model, &state);
    let view = ModelView {
        groups: model.groups.values().collect(),
        destinations: model
            .destinations
            .iter()
            .map(|(id, entry)| DestinationView {
                entry,
                freshness: freshness.remove(id).flatten(),
                hand_edit: hand_edits.remove(id),
            })
            .collect(),
        exits: state
            .exits
            .iter()
            .zip(per_exit)
            .map(|(exit, (label, ip_info))| ExitView {
                exit,
                label,
                ip_info,
            })
            .collect(),
        networks: &state.networks,
        clients: &state.clients,
        capabilities: app.core().driver().capabilities(),
        overlaps: overlap::of_effective(&model, &state),
        pending,
        persistent: app.core().persistent(),
    };
    Ok(Json(view).into_response())
}

/// The effective values of `list` that `pick` selects.
fn effective<T: Clone>(list: Vec<Stored<T>>, pick: impl Fn(&T) -> bool) -> Vec<T> {
    list.iter()
        .filter_map(Stored::effective)
        .filter(|value| pick(value))
        .cloned()
        .collect()
}

#[derive(Deserialize)]
struct GroupBody {
    name: String,
    /// Every device; `networks` and `devices` are then ignored.
    #[serde(default)]
    all: bool,
    #[serde(default)]
    networks: Vec<String>,
    #[serde(default)]
    devices: Vec<String>,
}

impl GroupBody {
    fn parse(self) -> Result<(String, Members), ApiError> {
        let name = validate_name(&self.name)?;
        if self.all {
            return Ok((name, Members::All));
        }
        let devices = self
            .devices
            .iter()
            .map(|mac| Mac::parse(mac))
            .collect::<Result<Vec<_>, _>>()?;
        let networks = self
            .networks
            .into_iter()
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .map(NetworkId);
        Ok((name, Members::some(networks, devices)?))
    }
}

async fn save_group<D: RouterDriver, F: Fetcher>(
    app: &App<D, F>,
    id: Option<GroupId>,
    body: GroupBody,
) -> Result<i64, ApiError> {
    let (name, members) = body.parse()?;
    let id = app
        .edit(move |repo| repo.save_group_draft(id, name, members))
        .await?;
    Ok(id.0)
}

async fn create_group<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(body): Json<GroupBody>,
) -> ApiResult {
    Ok(created(save_group(&app, None, body).await?))
}

async fn update_group<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
    Json(body): Json<GroupBody>,
) -> ApiResult {
    Ok(saved(save_group(&app, Some(GroupId(id)), body).await?))
}

async fn delete_group<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
) -> ApiResult {
    let id = GroupId(id);
    // M5: refused while a destination uses the group, applied or in a draft.
    let in_use = app
        .edit(move |repo| {
            let in_use = destinations_in_group(&repo.destinations()?, id);
            if in_use.is_empty() {
                repo.mark_deleted(Entity::Group(id))?;
            }
            Ok(in_use)
        })
        .await?;
    if in_use.is_empty() {
        Ok(done())
    } else {
        Err(ApiError::InUse(in_use))
    }
}

/// What a revert's write transaction found: the object's name, or the
/// destinations that still use a never-applied group (M5).
enum Reverted {
    Done(String),
    InUse(Vec<DestinationId>),
}

/// The name a stored row goes by, from its draft or its applied value.
fn stored_name<T>(s: &Stored<T>, name: impl Fn(&T) -> &str) -> String {
    s.effective()
        .or(s.applied.as_ref())
        .map(name)
        .unwrap_or_default()
        .to_owned()
}

/// Drops one group's draft (M11): reverting the creation of a group that was
/// never applied would remove the row, so it is refused while a destination
/// draft still uses it, exactly like a delete.
async fn revert_group<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
) -> ApiResult {
    let id = GroupId(id);
    let outcome = app
        .edit(move |repo| {
            let stored = repo
                .groups()?
                .into_iter()
                .find(|s| {
                    s.applied
                        .as_ref()
                        .or(s.effective())
                        .is_some_and(|g| g.id == id)
                })
                .ok_or_else(|| StoreError::NotFound(format!("groups #{}", id.0)))?;
            if stored.applied.is_none() {
                let in_use = destinations_in_group(&repo.destinations()?, id);
                if !in_use.is_empty() {
                    return Ok(Reverted::InUse(in_use));
                }
            }
            let name = stored_name(&stored, |g| &g.name);
            repo.drop_draft(Entity::Group(id))?;
            Ok(Reverted::Done(name))
        })
        .await?;
    match outcome {
        Reverted::InUse(ids) => Err(ApiError::InUse(ids)),
        Reverted::Done(name) => {
            app.core().revert(clock(), Entity::Group(id), &name).await;
            Ok(done())
        }
    }
}

#[derive(Deserialize)]
struct AddressBody {
    value: String,
    #[serde(default)]
    comment: String,
    /// The domain whose answers this address is checked against.
    #[serde(default)]
    watch_domain: Option<String>,
}

/// A manually entered address as the user gave it.
struct Manual {
    value: AddressValue,
    comment: String,
    watch_domain: Option<String>,
}

#[derive(Deserialize)]
struct DestinationBody {
    name: String,
    kind: DestinationKind,
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    list_url: Option<String>,
    /// `443, 8000-8010`; blank means all ports.
    #[serde(default)]
    ports: String,
    #[serde(default)]
    resolvers: Vec<IpAddr>,
    #[serde(default)]
    internal: bool,
    /// Manually entered addresses.
    #[serde(default)]
    addresses: Vec<AddressBody>,
}

const MAX_COMMENT: usize = 200;
const MAX_DOMAINS: usize = 100;
const MAX_RESOLVERS: usize = 5;

impl DestinationBody {
    fn parse(self) -> Result<(Destination, Vec<Manual>), ApiError> {
        let dynamic = matches!(self.kind, DestinationKind::Domains | DestinationKind::List);
        let mut domains: Vec<String> = Vec::new();
        for domain in self.domains {
            let domain = if dynamic {
                normalize_domain(&domain)?
            } else {
                domain.trim().trim_end_matches('.').to_ascii_lowercase()
            };
            if !domain.is_empty() && !domains.contains(&domain) {
                domains.push(domain);
            }
        }
        if dynamic && domains.len() > MAX_DOMAINS {
            return Err(invalid("at most 100 domains"));
        }
        if self.resolvers.len() > MAX_RESOLVERS {
            return Err(invalid("at most 5 resolvers"));
        }
        let list_url = match self.list_url.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(text) => Some(check_list_url(text)?.to_string()),
        };
        let mut addresses: Vec<Manual> = Vec::new();
        for entry in self.addresses {
            let value = AddressValue::parse(&entry.value)?;
            let comment = entry.comment.trim().to_owned();
            if comment.chars().count() > MAX_COMMENT || comment.chars().any(char::is_control) {
                return Err(invalid("comment must be up to 200 characters, one line"));
            }
            let watch_domain = match entry.watch_domain.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(_) if self.kind != DestinationKind::Addresses => {
                    return Err(invalid("watch_domain is for manual addresses only"));
                }
                Some(text) => Some(normalize_domain(text)?),
            };
            if !addresses.iter().any(|known| known.value == value) {
                addresses.push(Manual {
                    value,
                    comment,
                    watch_domain,
                });
            }
        }
        let destination = Destination {
            id: DestinationId(0),
            name: validate_name(&self.name)?,
            kind: self.kind,
            domains,
            list_url,
            ports: Ports::parse(&self.ports)?,
            resolvers: self.resolvers,
            internal: self.internal,
            read_only: None,
            groups: Default::default(),
            exits: Vec::new(),
            enabled: true,
            kill_switch: false,
        };
        Ok((destination, addresses))
    }
}

/// Address entries for the new list: an address kept from the current list
/// keeps its origin and dates, a new one is manual and dated `now`.
fn address_entries(
    current: &[AddressEntry],
    manual: Vec<Manual>,
    now: Timestamp,
) -> Vec<AddressEntry> {
    manual
        .into_iter()
        .map(|new| match current.iter().find(|e| e.value == new.value) {
            Some(known) => AddressEntry {
                comment: new.comment,
                watch_domain: new.watch_domain,
                ..known.clone()
            },
            None => AddressEntry {
                value: new.value,
                origin: Origin::Manual,
                comment: new.comment,
                first_seen: now,
                last_confirmed: now,
                watch_domain: new.watch_domain,
            },
        })
        .collect()
}

async fn save_destination<D: RouterDriver, F: Fetcher>(
    app: &App<D, F>,
    id: Option<DestinationId>,
    body: DestinationBody,
) -> Result<i64, ApiError> {
    let (mut destination, manual) = body.parse()?;
    let now = clock();
    let sourced = SourceConfig::of(&destination).is_some();
    let id = app
        .edit(move |repo| {
            let current = match id {
                Some(id) => {
                    let found = effective(repo.destinations()?, |d| d.id == id);
                    if found.iter().any(|d| d.read_only.is_some()) {
                        return Err(StoreError::Invalid(
                            "this router rule is shown but not edited by UniFork".into(),
                        ));
                    }
                    // M1: the body carries no routing; it stays as it was.
                    if let Some(found) = found.into_iter().next() {
                        destination.groups = found.groups;
                        destination.exits = found.exits;
                        destination.enabled = found.enabled;
                        destination.kill_switch = found.kill_switch;
                    }
                    repo.addresses(id)?
                }
                None => Vec::new(),
            };
            let addresses = address_entries(&current, manual, now);
            repo.save_destination_draft(id, destination, addresses)
        })
        .await?;
    // The plan builds the rule from the stored version; fetching it now, not on the
    // next scheduler tick, lets the queue opened right after the save use it. Sync
    // skips drafts, so this writes nothing to the router. A failed fetch is kept in
    // the refresh status the destination shows, and the tick retries it.
    if sourced && let Err(error) = app.core().refresh_destination(id, now).await {
        eprintln!("refresh after save of destination {}: {error}", id.0);
    }
    Ok(id.0)
}

async fn create_destination<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(body): Json<DestinationBody>,
) -> ApiResult {
    Ok(created(save_destination(&app, None, body).await?))
}

async fn update_destination<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
    Json(body): Json<DestinationBody>,
) -> ApiResult {
    Ok(saved(
        save_destination(&app, Some(DestinationId(id)), body).await?,
    ))
}

async fn delete_destination<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
) -> ApiResult {
    // M5: always marked; a live rule goes through the queue with a confirmation.
    let entity = Entity::Destination(DestinationId(id));
    app.edit(move |repo| repo.mark_deleted(entity)).await?;
    Ok(done())
}

/// Drops one destination's draft (M11): an Upsert reverts to the applied
/// value, a Delete un-marks it, and the creation of a never-applied
/// destination removes its row. Nothing references a destination, so no
/// consistency check is needed.
async fn revert_destination<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
) -> ApiResult {
    let id = DestinationId(id);
    let name = app
        .edit(move |repo| {
            let stored = repo
                .destinations()?
                .into_iter()
                .find(|s| {
                    s.applied
                        .as_ref()
                        .or(s.effective())
                        .is_some_and(|d| d.id == id)
                })
                .ok_or_else(|| StoreError::NotFound(format!("destinations #{}", id.0)))?;
            let name = stored_name(&stored, |d| &d.name);
            repo.drop_draft(Entity::Destination(id))?;
            Ok(name)
        })
        .await?;
    app.core()
        .revert(clock(), Entity::Destination(id), &name)
        .await;
    Ok(done())
}

/// The body of `PUT /destinations/{id}/routing` (M1).
#[derive(Deserialize)]
struct RoutingBody {
    #[serde(default)]
    groups: Vec<i64>,
    /// In order: the first connected one carries the traffic.
    #[serde(default)]
    exits: Vec<String>,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
    #[serde(default)]
    kill_switch: bool,
}

/// Saves the destination's groups, exits and switches as a draft (M1);
/// a failed check (M2) is 422 like any other invalid input. Two exits or more always get the kill switch.
async fn set_routing<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
    Json(body): Json<RoutingBody>,
) -> ApiResult {
    let id = DestinationId(id);
    let state = app.state(clock()).await?;
    let exits: Vec<_> = body
        .exits
        .iter()
        .map(|id| ExitId(id.trim().to_owned()))
        .collect();
    validate_exit_order(&exits, &state.exits).map_err(invalid)?;
    let kill_switch = body.kill_switch;
    let groups: BTreeSet<GroupId> = body.groups.into_iter().map(GroupId).collect();
    let enabled = body.enabled;
    app.edit(move |repo| {
        let known = effective(repo.groups()?, |g| groups.contains(&g.id));
        if known.len() != groups.len() {
            return Err(StoreError::Invalid("group not found".into()));
        }
        repo.save_routing(id, groups, exits, enabled, kill_switch)
    })
    .await?;
    Ok(saved(id.0))
}

/// What the destination would yield now; nothing is stored.
async fn preview<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(body): Json<DestinationBody>,
) -> ApiResult {
    let (destination, _) = body.parse()?;
    Ok(Json(app.core().preview(&destination, clock()).await?).into_response())
}

async fn refresh<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
) -> ApiResult {
    let outcome = app
        .core()
        .refresh_destination(DestinationId(id), clock())
        .await?;
    Ok(Json(RefreshView::from(outcome)).into_response())
}

/// The hand edit a choice is about: the rule revision it was shown in.
#[derive(Deserialize)]
struct HandEditChoice {
    revision: String,
}

/// Keeps the router's hand-edited addresses as a fixed list.
async fn keep_hand_edit<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
    Json(choice): Json<HandEditChoice>,
) -> ApiResult {
    app.core()
        .keep_hand_edit(DestinationId(id), choice.revision, clock())
        .await?;
    Ok(done())
}

/// Writes the tracked addresses over the router's hand edit.
async fn restore_tracking<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
    Json(choice): Json<HandEditChoice>,
) -> ApiResult {
    app.core()
        .restore_tracking(DestinationId(id), choice.revision, clock())
        .await?;
    Ok(done())
}

#[derive(Serialize)]
struct VersionSummary {
    id: ResolutionId,
    created_at: Timestamp,
    status: ResolutionStatus,
    count: usize,
    added: usize,
    removed: usize,
}

#[derive(Serialize)]
struct VersionDetail {
    id: ResolutionId,
    created_at: Timestamp,
    status: ResolutionStatus,
    entries: Vec<AddressEntry>,
    dropped: Vec<Dropped>,
    /// Against the Current version of the same config.
    added: Vec<AddressValue>,
    removed: Vec<AddressValue>,
}

/// The values in `new` that `old` lacks, and the other way round.
fn difference(
    new: &[AddressEntry],
    old: Option<&Resolution>,
) -> (Vec<AddressValue>, Vec<AddressValue>) {
    let values = |entries: &[AddressEntry]| -> BTreeSet<AddressValue> {
        entries.iter().map(|e| e.value.clone()).collect()
    };
    let new = values(new);
    let old = old.map(|v| values(&v.entries)).unwrap_or_default();
    (
        new.difference(&old).cloned().collect(),
        old.difference(&new).cloned().collect(),
    )
}

/// The hash of the source config in effect for destination `id`: `None` when
/// it has none (deleted by a draft, or a kind without a source). Fails with
/// 404 unless the destination is stored at all.
fn effective_config_hash(repo: &Repo, id: DestinationId) -> Result<Option<String>, StoreError> {
    let stored = repo
        .destinations()?
        .into_iter()
        .find(|s| {
            let draft = match &s.draft {
                Some(Draft::Upsert(d)) => Some(d),
                _ => None,
            };
            s.applied.as_ref().or(draft).is_some_and(|d| d.id == id)
        })
        .ok_or_else(|| StoreError::NotFound(format!("destinations #{}", id.0)))?;
    Ok(stored
        .effective()
        .and_then(SourceConfig::of)
        .map(|config| config.hash()))
}

/// Versions of the destination's effective source config, newest first, each
/// against the next older one. Versions of earlier configs stay stored until
/// pruned but are not listed: they cannot become current (V-R7).
async fn versions<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<i64>,
) -> ApiResult {
    let id = DestinationId(id);
    let list = app
        .core()
        .store()
        .read(move |repo| {
            let Some(hash) = effective_config_hash(repo, id)? else {
                return Ok(Vec::new());
            };
            let mut list = repo.resolutions(id)?;
            list.retain(|v| v.config_hash == hash);
            Ok(list)
        })
        .await?;
    let summaries: Vec<VersionSummary> = list
        .iter()
        .enumerate()
        .map(|(i, version)| {
            let (added, removed) = difference(&version.entries, list.get(i + 1));
            VersionSummary {
                id: version.id,
                created_at: version.created_at,
                status: version.status.clone(),
                count: version.entries.len(),
                added: added.len(),
                removed: removed.len(),
            }
        })
        .collect();
    Ok(Json(summaries).into_response())
}

/// The version `vid`, when it belongs to destination `id`.
fn destination_version(
    repo: &Repo,
    id: DestinationId,
    vid: ResolutionId,
) -> Result<Resolution, StoreError> {
    repo.resolution(vid)?
        .filter(|v| v.destination == id)
        .ok_or_else(|| StoreError::NotFound(format!("resolutions #{}", vid.0)))
}

async fn version<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path((id, vid)): Path<(i64, i64)>,
) -> ApiResult {
    let (id, vid) = (DestinationId(id), ResolutionId(vid));
    let (version, current) = app
        .core()
        .store()
        .read(move |repo| {
            let version = destination_version(repo, id, vid)?;
            let current = repo.current_resolution(id, &version.config_hash)?;
            Ok((version, current))
        })
        .await?;
    let (added, removed) = difference(&version.entries, current.as_ref());
    Ok(Json(VersionDetail {
        id: version.id,
        created_at: version.created_at,
        status: version.status,
        entries: version.entries,
        dropped: version.dropped,
        added,
        removed,
    })
    .into_response())
}

async fn accept_version<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path((id, vid)): Path<(i64, i64)>,
) -> ApiResult {
    let (id, vid) = (DestinationId(id), ResolutionId(vid));
    app.core()
        .store()
        .read(move |repo| destination_version(repo, id, vid))
        .await?;
    let report = app.core().accept_resolution(vid, clock()).await?;
    Ok(Json(ApplyView::from(report)).into_response())
}

async fn refresh_status<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    Ok(Json(app.core().refresh_summary(clock()).await?).into_response())
}

async fn refresh_now<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    let now = clock();
    let run = app.core().refresh_now(now).await?;
    app.log_run(&run, now).await;
    let mut summary = app.core().refresh_summary(clock()).await?;
    summary.include_failures(&run);
    Ok(Json(summary).into_response())
}

async fn refresh_settings<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    Ok(Json(app.core().refresh_settings().await?).into_response())
}

async fn set_refresh_settings<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(settings): Json<RefreshSettings>,
) -> ApiResult {
    app.core().set_refresh_settings(settings.clone()).await?;
    Ok(Json(settings).into_response())
}

#[derive(Serialize)]
struct RouterSettings {
    self_device: Option<String>,
    /// What auto-detection finds in the current router state; `null` when
    /// the machine matches no client.
    detected: Option<DetectedDevice>,
}

#[derive(Serialize)]
struct DetectedDevice {
    mac: String,
    name: Option<String>,
    ip: Option<String>,
}

/// The body of the router settings update: the field must be there, a
/// string or `null`.
#[derive(Deserialize)]
struct RouterSettingsUpdate {
    #[serde(deserialize_with = "present")]
    self_device: Option<String>,
}

/// Deserializes a field that may be `null` but not absent.
fn present<'de, T: Deserialize<'de>, De: serde::Deserializer<'de>>(
    deserializer: De,
) -> Result<Option<T>, De::Error> {
    Option::<T>::deserialize(deserializer)
}

async fn router_settings<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    let device = app.core().store().read(|repo| repo.self_device()).await?;
    let self_device = device.map(|mac| mac.to_string());
    let detected = match app.core().driver().read_state().await {
        Ok(state) => app.core().detect_device(&state).await.and_then(|mac| {
            state
                .clients
                .iter()
                .find(|c| c.mac == mac)
                .map(|c| DetectedDevice {
                    mac: c.mac.to_string(),
                    name: c.name.clone(),
                    ip: c.ip.map(|ip| ip.to_string()),
                })
        }),
        Err(error) => {
            eprintln!("router settings: state not read: {error}");
            None
        }
    };
    Ok(Json(RouterSettings {
        self_device,
        detected,
    })
    .into_response())
}

/// Chooses the device UniFork runs on, or clears the choice with `null`.
async fn set_router_settings<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(body): Json<RouterSettingsUpdate>,
) -> ApiResult {
    let device = body.self_device.as_deref().map(Mac::parse).transpose()?;
    let self_device = device.as_ref().map(ToString::to_string);
    app.core()
        .edit(move |repo| repo.set_self_device(device.as_ref()))
        .await?;
    Ok(Json(RouterSettings {
        self_device,
        detected: None,
    })
    .into_response())
}

/// Checks the exit's public address through a temporary rule written to the
/// router at once; a refusal is 422 with its `code`.
async fn check_exit_ip<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<String>,
) -> ApiResult {
    let id = ExitId(id);
    require_exit(&app, &id).await?;
    // The check runs on its own task: a client that goes away must not leave
    // the temporary rule on the router or the outcome out of the journal.
    let task = Arc::clone(&app);
    let checked = tokio::spawn(async move { task.core().check_exit_ip(&id, clock()).await });
    let result = checked.await.map_err(|error| {
        eprintln!("ip check: task failed: {error}");
        ApiError::Status(StatusCode::INTERNAL_SERVER_ERROR, "check failed".into())
    })?;
    match result {
        Ok(info) => Ok(Json(info).into_response()),
        Err(error) => Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({"error": error.to_string(), "code": error.code()})),
        )
            .into_response()),
    }
}

fn enabled_by_default() -> bool {
    true
}

/// The router's name of the exit; fails with 404 unless the router has it.
async fn require_exit<D: RouterDriver, F: Fetcher>(
    app: &App<D, F>,
    id: &ExitId,
) -> Result<String, ApiError> {
    let state = app.state(clock()).await?;
    match state.exits.iter().find(|exit| exit.id == *id) {
        Some(exit) => Ok(exit.name.clone()),
        None => Err(ApiError::Status(
            StatusCode::NOT_FOUND,
            format!("no exit {}", id.0),
        )),
    }
}

#[derive(Deserialize)]
struct LabelBody {
    label: String,
}

/// Local only, saved at once. An empty label, or one equal to the router's name
/// of the exit, clears it: the exit keeps following a rename on the router.
async fn set_exit_label<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<String>,
    Json(body): Json<LabelBody>,
) -> ApiResult {
    let label = body.label.trim();
    let label = if label.is_empty() {
        None
    } else {
        Some(validate_name(label)?)
    };
    let id = ExitId(id);
    let name = require_exit(&app, &id).await?;
    let label = label.filter(|label| *label != name.trim());
    app.core()
        .edit(move |repo| match label {
            Some(label) => repo.set_exit_label(&id, &label),
            None => repo.clear_exit_label(&id),
        })
        .await?;
    Ok(done())
}

#[derive(Deserialize)]
struct EnabledBody {
    enabled: bool,
}

/// Written to the router at once, outside the plan.
async fn set_exit_enabled<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<String>,
    Json(body): Json<EnabledBody>,
) -> ApiResult {
    let id = ExitId(id);
    require_exit(&app, &id).await?;
    let result = app
        .core()
        .set_exit_enabled(&id, body.enabled, clock())
        .await;
    eprintln!(
        "exit {} enabled={}: {}",
        id.0,
        body.enabled,
        if result.is_ok() { "verified" } else { "failed" }
    );
    result?;
    Ok(done())
}

/// A request body over this is refused with 413 before it is read: a 64 KiB
/// configuration plus its JSON escaping and the other fields.
const VPN_BODY_LIMIT: usize = 80 * 1024;
const VPN_CONFIG_LIMIT: usize = 64 * 1024;

/// Holds the configuration and the credentials, so no `Debug`: they are
/// never logged nor echoed (V3).
#[derive(Deserialize)]
struct VpnBody {
    kind: String,
    name: String,
    config: String,
    #[serde(default)]
    user: String,
    #[serde(default)]
    password: String,
}

/// Router write errors of the VPN routes: input the router would not take
/// is 400, a router refusal 502.
fn vpn_error(e: CoreError) -> ApiError {
    let status = match &e {
        CoreError::Driver(DriverError::Unsupported(_)) => StatusCode::BAD_REQUEST,
        CoreError::Driver(DriverError::Rejected(_)) => StatusCode::BAD_GATEWAY,
        _ => return e.into(),
    };
    ApiError::Status(status, e.to_string())
}

/// Imports a VPN exit: written to the router at once, outside the plan.
async fn create_vpn<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    body: Result<Json<VpnBody>, JsonRejection>,
) -> ApiResult {
    // The rejection text may quote the body; only its status goes out.
    let Json(body) =
        body.map_err(|r| ApiError::Status(r.status(), "invalid VPN request body".into()))?;
    let bad = |message: String| ApiError::Status(StatusCode::BAD_REQUEST, message);
    let name = validate_name(&body.name).map_err(|e| bad(e.to_string()))?;
    if body.config.trim().is_empty() || body.config.len() > VPN_CONFIG_LIMIT {
        return Err(bad("configuration must be 1 byte to 64 KiB".into()));
    }
    let vpn = match body.kind.as_str() {
        "wireguard" => NewVpn::WireGuard {
            name: name.clone(),
            config: body.config,
        },
        "openvpn" => NewVpn::OpenVpn {
            name: name.clone(),
            config: body.config,
            user: body.user,
            password: body.password,
        },
        _ => return Err(bad("kind must be wireguard or openvpn".into())),
    };
    let result = app.core().create_vpn(vpn, clock()).await;
    eprintln!(
        "vpn {name:?} import: {}",
        if result.is_ok() { "verified" } else { "failed" }
    );
    result.map_err(vpn_error)?;
    Ok(done())
}

/// Deletes a VPN exit on the router at once, outside the plan, and its
/// local label. Never a WAN; never while a destination leads to it.
async fn delete_vpn<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<String>,
) -> ApiResult {
    let id = ExitId(id);
    let state = app.state(clock()).await?;
    match state.exits.iter().find(|exit| exit.id == id) {
        None => {
            return Err(ApiError::Status(
                StatusCode::NOT_FOUND,
                format!("no exit {}", id.0),
            ));
        }
        Some(exit) if exit.kind == ExitKind::Wan => {
            return Err(ApiError::Status(
                StatusCode::BAD_REQUEST,
                "WAN cannot be deleted".into(),
            ));
        }
        Some(_) => {}
    }
    let result = app.core().delete_vpn(&id, clock()).await;
    eprintln!(
        "vpn {} delete: {}",
        id.0,
        match &result {
            Ok(()) => "verified",
            Err(CoreError::InUse(_)) => "refused, in use",
            Err(_) => "failed",
        }
    );
    result.map_err(vpn_error)?;
    Ok(done())
}

/// Who is logged in: only the configured name.
async fn about<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    let core = app.core();
    let about = app
        .runtime
        .about(core.driver(), core.store())
        .await
        .map_err(CoreError::from)?;
    Ok(Json(about).into_response())
}

async fn update_status<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    Ok(Json(app.updates.status().await.map_err(CoreError::from)?).into_response())
}

#[derive(Deserialize)]
struct UpdateSetting {
    enabled: bool,
}

async fn set_updates<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(setting): Json<UpdateSetting>,
) -> ApiResult {
    Ok(Json(
        app.updates
            .set_enabled(setting.enabled)
            .await
            .map_err(CoreError::from)?,
    )
    .into_response())
}

async fn check_updates<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    Ok(Json(app.updates.check().await.map_err(CoreError::from)?).into_response())
}

async fn set_automatic_updates<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(setting): Json<UpdateSetting>,
) -> ApiResult {
    Ok(Json(app.updates.set_automatic(setting.enabled).await?).into_response())
}

#[derive(Deserialize)]
struct InstallUpdate {
    version: semver::Version,
}

async fn install_update<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(request): Json<InstallUpdate>,
) -> ApiResult {
    let status = app.updates.install(request.version).await?.ok_or_else(|| {
        ApiError::Status(StatusCode::CONFLICT, "update cannot be installed".into())
    })?;
    Ok((StatusCode::ACCEPTED, Json(status)).into_response())
}

async fn session<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    Ok(Json(json!({ "user": app.auth.user() })).into_response())
}

/// Connection details of the router, no secret values.
async fn router_info<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    let driver = app.core().driver();
    let info = driver.info();
    Ok(Json(json!({
        "kind": info.kind,
        "controller": info.controller,
        "site": info.site,
        "auth": info.auth,
        "ca_pinned": info.ca_pinned,
        "capabilities": driver.capabilities(),
    }))
    .into_response())
}

/// Reads the router past the cache (read-only) and counts what it holds.
/// An unreachable router is an answer, not a failure of the request.
async fn router_check<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    let body = match app.core().check(clock()).await {
        Ok(state) => json!({
            "ok": true,
            "networks": state.networks.len(),
            "exits": state.exits.len(),
            "rules": state.rules.len(),
        }),
        Err(error) => json!({"ok": false, "error": error.to_string()}),
    };
    Ok(Json(body).into_response())
}

async fn plan<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    let items = app.core().plan(clock()).await?;
    let model = app.core().store().read(EffectiveModel::load).await?;
    Ok(Json(PlanView::new(items, &model)).into_response())
}

#[derive(Deserialize)]
struct ApplyBody {
    /// Plan item ids whose delete the user confirmed.
    #[serde(default)]
    confirmed: BTreeSet<String>,
}

async fn apply<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(body): Json<ApplyBody>,
) -> ApiResult {
    let report = app.core().apply(&body.confirmed, clock()).await?;
    let applied = report
        .items
        .iter()
        .filter(|(_, result)| *result == crate::core::ItemResult::Applied)
        .count();
    eprintln!("apply: {applied} of {} items applied", report.items.len());
    Ok(Json(ApplyView::from(report)).into_response())
}

async fn discard<D: RouterDriver, F: Fetcher>(State(app): AppState<D, F>) -> ApiResult {
    app.core().discard(clock()).await?;
    Ok(done())
}

/// The journal, newest first: `?object=` limits it to one object, `?limit=`
/// is at most 1000 entries and 200 unless asked.
async fn events<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    RawQuery(query): RawQuery,
) -> ApiResult {
    let mut object = None;
    let mut limit = 200;
    for (key, value) in url::form_urlencoded::parse(query.unwrap_or_default().as_bytes()) {
        match key.as_ref() {
            "object" => object = Some(value.into_owned()),
            "limit" => limit = value.parse().unwrap_or(limit),
            _ => {}
        }
    }
    let events = app.core().events(object, limit.clamp(1, 1000)).await?;
    Ok(Json(json!({ "events": events })).into_response())
}
