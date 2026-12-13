//! Core: the model, the store and the router driver brought together.

pub mod apply;
pub mod events;
pub mod failover;
pub mod import;
pub mod ipcheck;
pub mod overlap;
pub mod plan;
pub mod reason;
pub mod refresh;
pub mod selfdev;
pub(crate) mod settings;
pub mod settings_transfer;
pub mod source;
pub mod sync;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

pub use apply::{ApplyReport, ItemResult};
pub use import::ImportReport;
pub use reason::Reason;
pub use sync::SyncReport;

use crate::{
    driver::{DriverError, ExitKind, NewVpn, RouterDriver, RouterExit, RouterState},
    fetch::Fetcher,
    model::{
        Destination, DestinationId, ExitId, GroupId, IpNet, Level, Mac, ModelError, RuleId,
        Timestamp,
    },
    store::{Entity, Repo, Store, StoreError, Stored},
};
use events::{Watch, kind};
use plan::{EffectiveModel, PlanItem, applied_or_draft, build_plan, diverged_from_applied};
use selfdev::{Endpoint, LocalFacts, SystemFacts, detect_self};

/// How long a router state read stays fresh, in seconds.
const STATE_TTL: Timestamp = 60;

#[derive(Debug)]
pub enum CoreError {
    Store(StoreError),
    Driver(DriverError),
    /// Discard refused: these destinations' rules differ on the router from
    /// their applied state (R19).
    Diverged(Vec<DestinationId>),
    /// The address version belongs to another config than the destination's
    /// effective one.
    OtherConfig,
    /// Delete refused: these destinations still lead to the exit.
    InUse(Vec<DestinationId>),
    /// The destination's addresses carry no hand edit to resolve (any more).
    NoHandEdit,
    /// The router was written and the record of it was not saved; the next
    /// look of the router saves it.
    NotSaved(StoreError),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Store(e) => write!(f, "{e}"),
            CoreError::Driver(e) => write!(f, "{e}"),
            CoreError::Diverged(destinations) => write!(
                f,
                "destinations differ on the router from their applied state: {}",
                joined(destinations)
            ),
            CoreError::OtherConfig => f.write_str("the version belongs to another configuration"),
            CoreError::InUse(destinations) => {
                write!(f, "exit is used by destinations: {}", joined(destinations))
            }
            CoreError::NoHandEdit => {
                f.write_str("the router's addresses are no longer edited by hand")
            }
            CoreError::NotSaved(e) => write!(f, "{}: {e}", apply::NOT_SAVED),
        }
    }
}

fn joined(ids: &[DestinationId]) -> String {
    let ids: Vec<String> = ids.iter().map(|d| d.0.to_string()).collect();
    ids.join(", ")
}

impl std::error::Error for CoreError {}

impl From<StoreError> for CoreError {
    fn from(e: StoreError) -> CoreError {
        CoreError::Store(e)
    }
}

impl From<DriverError> for CoreError {
    fn from(e: DriverError) -> CoreError {
        CoreError::Driver(e)
    }
}

/// The facade the web layer talks to: one router, one network fetcher, one store.
pub struct Service<D: RouterDriver, F: Fetcher> {
    driver: D,
    fetcher: F,
    store: Store,
    /// One apply (or discard) at a time.
    write: tokio::sync::Mutex<()>,
    /// Bumped each time a holder of `write` lets go: a read taken before the
    /// bump may be older than what the router holds now.
    writes: AtomicU64,
    // Serializes scheduled and manual refreshes across network reads.
    refresh_run: tokio::sync::Mutex<()>,
    cache: Mutex<StateCache>,
    /// Rule revisions in the router state the last `plan` was built from:
    /// what the user saw before applying.
    shown: Mutex<Option<Revisions>>,
    /// What `observe` saw last.
    watch: Mutex<Watch>,
    /// The machine's own MACs and local address, for self-detection.
    facts: Mutex<Arc<dyn LocalFacts>>,
    /// The last IP check that succeeded: its rule may still route for a moment.
    last_check: Mutex<Option<ipcheck::LastCheck>>,
    /// Reserved ranges the guards let through; only tests fill it.
    reserved_allowed: OnceLock<Vec<IpNet>>,
}

/// The write lock; letting it go counts one write, which tells router reads
/// taken before it that the rules may have moved since.
pub(crate) struct WriteGuard<'a> {
    writes: &'a AtomicU64,
    counted: bool,
    _lock: tokio::sync::MutexGuard<'a, ()>,
}

impl WriteGuard<'_> {
    /// Lets the lock go without counting a write: the holder wrote no router
    /// rule, so reads taken before it still show the router as it is.
    pub(crate) fn release_unwritten(mut self) {
        self.counted = false;
    }
}

impl Drop for WriteGuard<'_> {
    fn drop(&mut self) {
        if self.counted {
            self.writes.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Rule id → router revision.
pub(crate) type Revisions = BTreeMap<RuleId, String>;

fn revisions(state: &RouterState) -> Revisions {
    state
        .rules
        .iter()
        .filter_map(|r| Some((r.id.clone()?, r.revision.clone())))
        .collect()
}

/// The last router read and when it was taken. Every `refresh` starts a new
/// generation; a read that began in an older one is never stored, so a read
/// overtaken by an apply cannot bring back the state from before it.
#[derive(Default)]
struct StateCache {
    generation: u64,
    entry: Option<(Timestamp, RouterState)>,
}

impl StateCache {
    /// The cached read, when taken within the last `max_age` seconds (never
    /// older than `STATE_TTL`).
    fn fresh(&self, now: Timestamp, max_age: Timestamp) -> Option<&RouterState> {
        self.entry
            .as_ref()
            .filter(|(at, _)| (*at..*at + max_age.min(STATE_TTL)).contains(&now))
            .map(|(_, state)| state)
    }

    /// Stores a read begun in `generation`, unless a refresh came since.
    fn store(&mut self, generation: u64, now: Timestamp, state: RouterState) -> bool {
        let current = generation == self.generation;
        if current {
            self.entry = Some((now, state));
        }
        current
    }

    fn invalidate(&mut self) {
        self.generation += 1;
        self.entry = None;
    }
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    pub fn new(driver: D, fetcher: F, store: Store) -> Service<D, F> {
        Service {
            driver,
            fetcher,
            store,
            write: tokio::sync::Mutex::new(()),
            writes: AtomicU64::new(0),
            refresh_run: tokio::sync::Mutex::new(()),
            cache: Mutex::new(StateCache::default()),
            shown: Mutex::new(None),
            watch: Mutex::new(Watch::default()),
            facts: Mutex::new(Arc::new(SystemFacts)),
            last_check: Mutex::new(None),
            reserved_allowed: OnceLock::new(),
        }
    }

    /// Replaces how the machine's own facts are gathered; tests inject data.
    pub fn set_local_facts(&self, facts: impl LocalFacts) {
        *self.facts.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(facts);
    }

    /// The device UniFork runs on: the saved choice, else the one detected
    /// from `state`'s clients and the machine's own facts.
    pub async fn self_device(&self, state: &RouterState) -> Option<Mac> {
        let saved = self.store.read(|repo| repo.self_device()).await;
        match saved {
            Ok(Some(mac)) => Some(mac),
            Ok(None) => self.detect_device(state).await,
            Err(error) => {
                eprintln!("self device: {error}");
                None
            }
        }
    }

    /// What auto-detection finds in `state`'s clients, whatever is saved.
    pub async fn detect_device(&self, state: &RouterState) -> Option<Mac> {
        let (host, port) = self.driver.router_endpoint();
        let endpoint = Endpoint { host, port };
        let facts = Arc::clone(&*self.facts.lock().unwrap_or_else(|e| e.into_inner()));
        let facts = tokio::task::spawn_blocking(move || facts.gather(&endpoint))
            .await
            .unwrap_or_default();
        detect_self(&state.clients, &facts.macs, &facts.ips)
    }

    /// Takes the write lock, one router writer at a time.
    pub(crate) async fn lock_write(&self) -> WriteGuard<'_> {
        WriteGuard {
            writes: &self.writes,
            counted: true,
            _lock: self.write.lock().await,
        }
    }

    /// How many write-lock holders have finished.
    pub(crate) fn write_count(&self) -> u64 {
        self.writes.load(Ordering::SeqCst)
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Whether the data outlives the process.
    pub fn persistent(&self) -> bool {
        self.store.persistent()
    }

    pub fn driver(&self) -> &D {
        &self.driver
    }

    /// The fetcher, so tests can script what it answers.
    #[cfg(any(test, feature = "fake-driver"))]
    pub fn fetcher(&self) -> &F {
        &self.fetcher
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, StateCache> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The router state, read at most once per 60 s of `now`.
    pub async fn state(&self, now: Timestamp) -> Result<RouterState, CoreError> {
        self.state_within(now, STATE_TTL).await
    }

    /// The cached router state when it was read within the last `max_age`
    /// seconds of `now` and no refresh came since, else a fresh read that is
    /// stored like `state` does.
    pub async fn state_within(
        &self,
        now: Timestamp,
        max_age: Timestamp,
    ) -> Result<RouterState, CoreError> {
        let generation = {
            let cache = self.cache();
            if let Some(state) = cache.fresh(now, max_age) {
                return Ok(state.clone());
            }
            cache.generation
        };
        let state = self.driver.read_state().await?;
        self.cache().store(generation, now, state.clone());
        Ok(state)
    }

    /// Reads the router bypassing the cache, then keeps that state cached.
    pub async fn check(&self, now: Timestamp) -> Result<RouterState, CoreError> {
        self.refresh();
        self.state(now).await
    }

    /// Forgets the cached router state; the next `state` reads the router,
    /// and reads already under way are not cached.
    pub fn refresh(&self) {
        self.cache().invalidate();
    }

    fn shown(&self) -> std::sync::MutexGuard<'_, Option<Revisions>> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The plan against the (cached) router state; remembers that state as
    /// the one shown, for `apply` to detect rules changed since.
    pub async fn plan(&self, now: Timestamp) -> Result<Vec<PlanItem>, CoreError> {
        let state = self.state(now).await?;
        *self.shown() = Some(revisions(&state));
        let (model, settings) = self
            .store
            .read(|repo| {
                Ok((
                    EffectiveModel::load(repo)?,
                    settings::draft::plan_item(repo)?,
                ))
            })
            .await?;
        let mut plan = build_plan(&model, &state, &self.driver.capabilities());
        plan.extend(settings);
        Ok(plan)
    }

    pub async fn tick_backups(&self, now: Timestamp) -> Result<(), StoreError> {
        self.store.tick_backups(now).await
    }

    pub async fn restore_backup(
        &self,
        source: crate::store::backups::RestoreSource,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        self.store.restore_backup(source, now).await?;
        self.refresh();
        *self.shown() = None;
        *self.watch() = Watch::default();
        Ok(())
    }

    /// Applies the plan built from a fresh router read, never the cache, so a
    /// stale state can never recreate a rule that exists. A linked rule that
    /// is not on the router as the last shown plan saw it (other revision,
    /// deleted since), or changes between that read and its write, ends in
    /// `Conflict` and keeps its draft. A successful read uses the shown state
    /// up: until the next `plan`, every linked rule is a `Conflict`.
    /// `now` stamps the journal: one event per plan item. The cache is
    /// dropped afterwards either way.
    pub async fn apply(
        &self,
        confirmed: &BTreeSet<String>,
        now: Timestamp,
    ) -> Result<ApplyReport, CoreError> {
        let _guard = self.lock_write().await;
        self.store.backup_before_apply(now).await?;
        let result = self.apply_locked(confirmed).await;
        self.refresh();
        let (report, labels) = result?;
        for (id, result) in &report.items {
            let (title, name) = labels
                .get(id)
                .map_or(("", None), |(t, n)| (t, n.as_deref()));
            let (level, text, params) = events::apply_event(title, name, result);
            self.record(now, level, kind::APPLY, id, params, text).await;
        }
        Ok(report)
    }

    async fn apply_locked(
        &self,
        confirmed: &BTreeSet<String>,
    ) -> Result<(ApplyReport, BTreeMap<String, (String, Option<String>)>), CoreError> {
        let state = self.driver.read_state().await?;
        let shown = self.shown().take();
        let (model, settings) = self
            .store
            .read(|repo| {
                Ok((
                    EffectiveModel::load(repo)?,
                    settings::draft::plan_item(repo)?,
                ))
            })
            .await?;
        let mut plan = build_plan(&model, &state, &self.driver.capabilities());
        plan.extend(settings);
        let labels = plan
            .iter()
            .map(|item| {
                (
                    item.id.clone(),
                    (item.title.clone(), model.name_of(&item.id)),
                )
            })
            .collect();
        let report = apply::execute(
            &self.driver,
            &self.store,
            &model,
            &state,
            plan,
            confirmed,
            shown.as_ref(),
        )
        .await?;
        Ok((report, labels))
    }

    /// Runs a draft mutation in one store transaction, never in the middle of
    /// an apply: a draft saved while the router is being written would else be
    /// promoted without reaching the router.
    pub async fn edit<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Repo) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, CoreError> {
        let _guard = self.lock_write().await;
        Ok(self.store.write(f).await?)
    }

    /// First run: imports the router's rules when the store has no data yet.
    /// A store with data has nothing to import, so the router is not read and
    /// may be down (R21). Holds the write lock, so it never interleaves with
    /// an apply or an edit.
    pub async fn import_if_empty(&self, now: Timestamp) -> Result<ImportReport, CoreError> {
        if !self.store.read(|repo| repo.is_empty()).await? {
            return Ok(ImportReport::default());
        }
        let state = self.state(now).await?;
        let _guard = self.lock_write().await;
        import::import_if_empty(&self.store, &state, now).await
    }

    /// Drops every draft, unless the router already carries part of them
    /// (R19): then nothing is dropped and the destinations whose rules differ
    /// on the router from their applied state are returned in `Diverged`.
    pub async fn discard(&self, now: Timestamp) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        let state = self.driver.read_state().await?;
        let model = self.store.read(EffectiveModel::load).await?;
        let diverged = diverged_from_applied(&model, &state, &self.driver.capabilities());
        if !diverged.is_empty() {
            return Err(CoreError::Diverged(diverged));
        }
        self.store
            .write(|repo| {
                repo.discard_all_drafts()?;
                settings::draft::discard(repo)
            })
            .await?;
        self.record(
            now,
            Level::Info,
            kind::DISCARD,
            events::ROUTER,
            events::params(None, None),
            "Drafts discarded".into(),
        )
        .await;
        Ok(())
    }

    /// Journals that one object's draft was reverted (M11). The draft is
    /// already dropped by the caller's `edit`; this only records the line.
    pub async fn revert(&self, now: Timestamp, entity: Entity, name: &str) {
        let object = entity.object_id();
        self.record(
            now,
            Level::Info,
            kind::REVERT,
            &object,
            events::params(Some(name), None),
            format!("Changes to \"{name}\" reverted"),
        )
        .await;
    }

    /// Switches a router exit on or off directly, outside the plan.
    /// Takes the write lock, so it never interleaves with an apply or a sync.
    pub async fn set_exit_enabled(
        &self,
        id: &ExitId,
        enabled: bool,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        let name = self.exit_name(id);
        let result = self.driver.set_exit_enabled(id, enabled).await;
        self.refresh();
        if let Err(error) = &result {
            eprintln!("exit {}: toggle failed: {error}", id.0);
            let shown = name.as_deref().unwrap_or(&id.0);
            let verb = if enabled { "enable" } else { "disable" };
            self.record(
                now,
                Level::Error,
                kind::EXIT_TOGGLE_FAILED,
                &format!("exit:{}", id.0),
                events::variant(events::params(name.as_deref(), None), verb),
                format!("Could not {verb} exit \"{shown}\""),
            )
            .await;
        }
        result?;
        let (kind, text) = if enabled {
            (kind::EXIT_ENABLED, "enabled")
        } else {
            (kind::EXIT_DISABLED, "disabled")
        };
        let shown = name.as_deref().unwrap_or(&id.0);
        self.record(
            now,
            Level::Info,
            kind,
            &format!("exit:{}", id.0),
            events::params(name.as_deref(), None),
            format!("Exit \"{shown}\" {text}"),
        )
        .await;
        Ok(())
    }

    /// The exit's name from the last router read, if there is one.
    fn exit_name(&self, id: &ExitId) -> Option<String> {
        let cache = self.cache();
        let (_, state) = cache.entry.as_ref()?;
        let exit = state.exits.iter().find(|e| &e.id == id)?;
        Some(exit.name.clone())
    }

    /// Creates a VPN exit on the router directly, outside the plan.
    /// The new exit is marked for its one IP check by its new id; when the
    /// router cannot be read before the create, no check is set up.
    /// Only the name goes to the journal, never the configuration or the
    /// driver's refusal text, which may quote it.
    pub async fn create_vpn(&self, vpn: NewVpn, now: Timestamp) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        let name = match &vpn {
            NewVpn::WireGuard { name, .. } | NewVpn::OpenVpn { name, .. } => name.clone(),
        };
        let known = self.exit_ids().await;
        let result = self.driver.create_vpn(&vpn).await;
        self.refresh();
        if let (Ok(()), Some(known)) = (&result, &known) {
            self.note_vpn_for_check(&name, known).await;
        }
        let (level, event, text) = match &result {
            Ok(()) => (
                Level::Info,
                kind::VPN_CREATED,
                format!("VPN \"{name}\" created"),
            ),
            Err(_) => (
                Level::Error,
                kind::VPN_CREATE_FAILED,
                format!("Could not create VPN \"{name}\""),
            ),
        };
        self.record(
            now,
            level,
            event,
            events::ROUTER,
            events::params(Some(&name), None),
            text,
        )
        .await;
        Ok(result?)
    }

    /// Deletes a VPN exit on the router directly, then its local label.
    /// Refused with `InUse` while a destination leads to it (M5): an applied
    /// one, whose rule is on the router until the next apply, or an Upsert
    /// draft. The check holds the write lock, so no apply or edit slips in
    /// between.
    pub async fn delete_vpn(&self, id: &ExitId, now: Timestamp) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        let name = self.exit_name(id);
        let destinations = self.store.read(|repo| repo.destinations()).await?;
        let in_use = destinations_on_exit(&destinations, id);
        if !in_use.is_empty() {
            return Err(CoreError::InUse(in_use));
        }
        let result = self.driver.delete_vpn(id).await;
        self.refresh();
        if let Err(error) = &result {
            eprintln!("exit {}: delete failed: {error}", id.0);
            let shown = name.as_deref().unwrap_or(&id.0);
            self.record(
                now,
                Level::Error,
                kind::VPN_DELETE_FAILED,
                &format!("exit:{}", id.0),
                events::params(name.as_deref(), None),
                format!("Could not delete VPN \"{shown}\""),
            )
            .await;
        }
        result?;
        let label = id.clone();
        self.store
            .write(move |repo| {
                repo.clear_exit_label(&label)?;
                repo.set_ip_check_pending(&label, false)
            })
            .await?;
        let shown = name.as_deref().unwrap_or(&id.0).to_string();
        self.record(
            now,
            Level::Info,
            kind::VPN_DELETED,
            &format!("exit:{}", id.0),
            events::params(name.as_deref(), None),
            format!("VPN \"{shown}\" deleted"),
        )
        .await;
        Ok(())
    }
}

/// Destinations whose applied value or Upsert draft leads to `exit`.
pub fn destinations_on_exit(list: &[Stored<Destination>], exit: &ExitId) -> Vec<DestinationId> {
    destinations_where(list, |d| d.exits.contains(exit))
}

/// Validates the ordered exits for both manual routing edits and imported drafts.
pub(crate) fn validate_exit_order(ids: &[ExitId], known: &[RouterExit]) -> Result<(), ModelError> {
    let mut seen = BTreeSet::new();
    for id in ids {
        let exit = known
            .iter()
            .find(|exit| exit.id == *id)
            .ok_or_else(|| ModelError::new(format!("no exit {}", id.0)))?;
        if !seen.insert(id) {
            return Err(ModelError::new("exits must not repeat"));
        }
        if exit.kind == ExitKind::Wan && ids.len() > 1 {
            return Err(ModelError::new("WAN can only be the only exit"));
        }
    }
    Ok(())
}

/// Destinations whose applied value or Upsert draft uses `group`.
pub fn destinations_in_group(list: &[Stored<Destination>], group: GroupId) -> Vec<DestinationId> {
    destinations_where(list, |d| d.groups.contains(&group))
}

fn destinations_where(
    list: &[Stored<Destination>],
    pick: impl Fn(&Destination) -> bool,
) -> Vec<DestinationId> {
    list.iter()
        .filter(|stored| applied_or_draft(stored, &pick))
        .filter_map(|stored| stored.applied.as_ref().or(stored.effective()))
        .map(|d| d.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> RouterState {
        RouterState {
            networks: Vec::new(),
            clients: Vec::new(),
            exits: Vec::new(),
            rules: Vec::new(),
        }
    }

    #[test]
    fn read_started_before_refresh_is_not_cached() {
        let mut cache = StateCache::default();
        let generation = cache.generation;
        cache.invalidate();
        assert!(!cache.store(generation, 100, state()));
        assert!(cache.fresh(100, STATE_TTL).is_none());
    }

    #[test]
    fn read_in_current_generation_is_cached_for_60_seconds() {
        let mut cache = StateCache::default();
        assert!(cache.store(cache.generation, 100, state()));
        assert!(cache.fresh(100, STATE_TTL).is_some());
        assert!(cache.fresh(159, STATE_TTL).is_some());
        assert!(cache.fresh(160, STATE_TTL).is_none());
        assert!(cache.fresh(99, STATE_TTL).is_none());
        cache.invalidate();
        assert!(cache.fresh(100, STATE_TTL).is_none());
    }
}
