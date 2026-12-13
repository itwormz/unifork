//! The event journal: what the core writes down for the user and for stdout.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::MutexGuard,
};

use super::{Service, apply::ItemResult, reason};
use crate::{
    driver::{ExitStatus, RouterDriver, RouterState},
    fetch::Fetcher,
    model::{AddressValue, DestinationId, Event, ExitId, Level, RuleId, Timestamp},
    store::StoreError,
};

/// Event kinds; the UI picks its wording by these.
pub mod kind {
    pub const APPLY: &str = "apply";
    pub const DISCARD: &str = "discard";
    pub const REVERT: &str = "revert";
    pub const EXIT_ENABLED: &str = "exit_enabled";
    pub const EXIT_DISABLED: &str = "exit_disabled";
    pub const VPN_CREATED: &str = "vpn_created";
    pub const VPN_CREATE_FAILED: &str = "vpn_create_failed";
    pub const VPN_DELETED: &str = "vpn_deleted";
    pub const VPN_DELETE_FAILED: &str = "vpn_delete_failed";
    pub const EXIT_TOGGLE_FAILED: &str = "exit_toggle_failed";
    pub const EXIT_UP: &str = "exit_up";
    pub const EXIT_DOWN: &str = "exit_down";
    pub const ROUTER_LOST: &str = "router_lost";
    pub const ROUTER_BACK: &str = "router_back";
    pub const SYNC: &str = "sync";
    pub const EXIT_SWITCHED: &str = "exit_switched";
    pub const EXITS_ALL_DOWN: &str = "exits_all_down";
    pub const EXITS_BACK: &str = "exits_back";
    pub const SWITCH_CONFLICT: &str = "switch_conflict";
    pub const SWITCH_FAILED: &str = "switch_failed";
    pub const EXIT_IP_CHECKED: &str = "exit_ip_checked";
    pub const EXIT_IP_CHECK_FAILED: &str = "exit_ip_check_failed";
    /// A check rule could not be deleted right after its check.
    pub const CHECK_RULE_LEFT: &str = "check_rule_left";
    /// Two applied destinations started to catch the same traffic for different exits.
    pub const OVERLAP: &str = "overlap";
    pub const RULE_CHANGED: &str = "rule_changed";
    pub const RULE_GONE: &str = "rule_gone";
    pub const RULE_NEW: &str = "rule_new";
    pub const HAND_EDIT: &str = "hand_edit";
    pub const HAND_EDIT_KEPT: &str = "hand_edit_kept";
    pub const HAND_EDIT_RESTORED: &str = "hand_edit_restored";
}

/// How old a cached router read may be for `observe` to reuse it, in seconds.
pub const OBSERVE_FRESH: Timestamp = 5;

/// The object of events about the router itself.
pub const ROUTER: &str = "router";

/// What `observe` saw last: the baseline for the next transition.
#[derive(Default)]
pub(super) struct Watch {
    /// Whether each known exit was connected.
    exits: BTreeMap<ExitId, bool>,
    lost: bool,
    /// Sync problems already journaled per destination, until it syncs cleanly.
    sync: BTreeMap<DestinationId, BTreeSet<String>>,
    /// Since when each exit is `Connected` without a break, as far as
    /// `observe` saw: exits connected at its first look count from then.
    pub(super) connected_since: BTreeMap<ExitId, Timestamp>,
    /// Destinations whose exits are all down, journaled until one is back.
    pub(super) all_down: BTreeSet<DestinationId>,
    /// Destinations whose switch was refused as changed outside, journaled
    /// until their rule matches the applied state again.
    pub(super) conflicts: BTreeSet<DestinationId>,
    /// Overlapping applied destinations already journaled; `None` before the
    /// first look, which only sets the baseline.
    pub(super) overlaps: Option<BTreeSet<(DestinationId, DestinationId)>>,
    /// Hand edits of tracked addresses already journaled, with the router's
    /// list each was journaled for; `None` before the first look, which only
    /// sets the baseline.
    pub(super) hand_edits: Option<BTreeMap<DestinationId, BTreeSet<AddressValue>>>,
    /// Destinations whose rule was missing at the last look, with that rule:
    /// a second miss of the same rule in a row turns them off, so one odd
    /// read does not.
    pub(super) gone_once: BTreeSet<(DestinationId, RuleId)>,
    /// The write count before the router read of the last `observe`.
    pub(super) read_at_write: u64,
}

/// Params for an event: the object's name when known, a reason when there is one.
pub fn params(name: Option<&str>, reason: Option<&str>) -> BTreeMap<String, String> {
    let mut params = BTreeMap::new();
    if let Some(name) = name {
        params.insert("name".to_string(), name.to_string());
    }
    if let Some(reason) = reason {
        params.insert("reason".to_string(), reason.to_string());
    }
    params
}

/// The stdout line of a journal entry.
pub(super) fn print(level: Level, kind: &str, object: &str, text: &str) {
    println!("{} {kind} {object}: {text}", level.as_str());
}

/// `params` with the `variant` the UI words an event of several shapes by.
pub fn variant(mut params: BTreeMap<String, String>, variant: &str) -> BTreeMap<String, String> {
    params.insert("variant".into(), variant.into());
    params
}

/// The level, text and params of one apply result. The UI words it by the
/// `variant` param; a skip carries its reasons' `codes` too.
pub(super) fn apply_event(
    title: &str,
    name: Option<&str>,
    result: &ItemResult,
) -> (Level, String, BTreeMap<String, String>) {
    let mut params = params(name, None);
    let (level, variant, text) = match result {
        ItemResult::Applied => (Level::Info, "applied", format!("Applied: {title}")),
        ItemResult::Skipped(reasons) => {
            let reason: Vec<String> = reasons.iter().map(ToString::to_string).collect();
            params.insert("reason".into(), reason.join(", "));
            params.insert("codes".into(), reason::codes_json(reasons));
            (Level::Info, "skipped", format!("Skipped: {title}"))
        }
        ItemResult::Conflict => (
            Level::Warn,
            "conflict",
            format!("Conflict: the rule was changed on the router ({title})"),
        ),
        ItemResult::Failed(reason) => {
            params.insert("reason".into(), reason.clone());
            (Level::Error, "failed", format!("Could not apply: {title}"))
        }
    };
    (level, text, self::variant(params, variant))
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    pub(super) fn watch(&self) -> MutexGuard<'_, Watch> {
        self.watch.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether `problem` of the destination's sync is new since its last clean
    /// sync, and remembers it: the scheduler retries a failing sync every tick.
    pub fn note_sync_problem(&self, id: DestinationId, problem: &str) -> bool {
        self.watch()
            .sync
            .entry(id)
            .or_default()
            .insert(problem.to_string())
    }

    /// The destination synced cleanly: its problems are news again if they return.
    pub fn note_sync_clean(&self, id: DestinationId) {
        self.watch().sync.remove(&id);
    }

    /// Writes one journal entry and the same line to stdout. A store failure
    /// goes to stderr and never reaches the caller. Takes only the store's own
    /// lock, so it is safe under the write lock.
    pub async fn record(
        &self,
        now: Timestamp,
        level: Level,
        kind: &str,
        object: &str,
        params: BTreeMap<String, String>,
        text: String,
    ) -> bool {
        print(level, kind, object, &text);
        let (kind_owned, object_owned) = (kind.to_string(), object.to_string());
        let result = self
            .store
            .write(move |repo| {
                repo.add_event(now, level, &kind_owned, &object_owned, &params, &text)
            })
            .await;
        if let Err(error) = &result {
            eprintln!("events: not written: {error}");
        }
        result.is_ok()
    }

    /// The journal, newest first, optionally of one object.
    pub async fn events(
        &self,
        object: Option<String>,
        limit: usize,
    ) -> Result<Vec<Event>, StoreError> {
        self.store
            .read(move |repo| repo.events(object.as_deref(), limit))
            .await
    }

    /// Reads the router and writes what changed since the last look: the
    /// router lost (once) and back, and exits going from or to `Connected`.
    /// The first look only sets the baseline (M10). Returns the state read,
    /// `None` when the router is unavailable.
    pub async fn observe(&self, now: Timestamp) -> Option<RouterState> {
        let writes = self.write_count();
        let read = self.state_within(now, OBSERVE_FRESH).await;
        let mut events = Vec::new();
        {
            let mut watch = self.watch();
            watch.read_at_write = writes;
            match &read {
                Err(error) => {
                    if !watch.lost {
                        watch.lost = true;
                        // The reason reaches the service log, where an
                        // untrusted certificate names the fingerprint to set.
                        events.push((
                            Level::Error,
                            kind::ROUTER_LOST,
                            ROUTER.to_string(),
                            params(None, Some(&error.to_string())),
                            format!("No connection to the router: {error}"),
                        ));
                    }
                }
                Ok(state) => {
                    if watch.lost {
                        watch.lost = false;
                        events.push((
                            Level::Info,
                            kind::ROUTER_BACK,
                            ROUTER.to_string(),
                            params(None, None),
                            "Connection to the router restored".to_string(),
                        ));
                    }
                    let mut seen = BTreeMap::new();
                    for exit in &state.exits {
                        let connected = exit.status == ExitStatus::Connected;
                        let was = watch.exits.get(&exit.id).copied();
                        seen.insert(exit.id.clone(), connected);
                        if connected {
                            watch.connected_since.entry(exit.id.clone()).or_insert(now);
                        } else {
                            watch.connected_since.remove(&exit.id);
                        }
                        let (level, kind, text) = match was {
                            Some(true) if !connected => (
                                Level::Warn,
                                kind::EXIT_DOWN,
                                format!("Exit \"{}\" disconnected", exit.name),
                            ),
                            Some(false) if connected => (
                                Level::Info,
                                kind::EXIT_UP,
                                format!("Exit \"{}\" connected", exit.name),
                            ),
                            _ => continue,
                        };
                        events.push((
                            level,
                            kind,
                            format!("exit:{}", exit.id.0),
                            params(Some(&exit.name), None),
                            text,
                        ));
                    }
                    watch.connected_since.retain(|id, _| seen.contains_key(id));
                    watch.exits = seen;
                }
            }
        }
        for (level, kind, object, params, text) in events {
            self.record(now, level, kind, &object, params, text).await;
        }
        read.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::CoreError;
    use crate::{
        driver::{
            DriverError, ExitKind, NewVpn, RouterExit, RouterState,
            fake::{FakeDriver, FakeOp},
        },
        fetch::fake::FakeFetcher,
        model::{Destination, DestinationKind, Members, NetworkId, Ports},
        store::Store,
    };

    const NOW: Timestamp = 1_800_000_000;
    const EXIT: &str = "wg1";

    fn service() -> Service<FakeDriver, FakeFetcher> {
        let driver = FakeDriver::new(RouterState {
            networks: Vec::new(),
            clients: Vec::new(),
            exits: vec![RouterExit {
                id: ExitId(EXIT.into()),
                name: "WireGuard".into(),
                kind: ExitKind::WireGuard,
                enabled: true,
                status: ExitStatus::Connected,
                addresses: Vec::new(),
                peer: None,
                server: None,
            }],
            rules: Vec::new(),
        });
        Service::new(driver, FakeFetcher::new(), Store::open_memory())
    }

    async fn kinds(service: &Service<FakeDriver, FakeFetcher>) -> Vec<String> {
        let mut events = service.events(None, 100).await.unwrap();
        events.reverse();
        events.into_iter().map(|e| e.kind).collect()
    }

    #[tokio::test]
    async fn observe_writes_only_connected_transitions() {
        let service = service();
        let id = ExitId(EXIT.into());
        service.observe(NOW).await;
        assert!(kinds(&service).await.is_empty());

        service
            .driver()
            .set_exit_status(&id, ExitStatus::Connecting);
        service.observe(NOW + 30).await;
        assert_eq!(kinds(&service).await, ["exit_down"]);

        service
            .driver()
            .set_exit_status(&id, ExitStatus::Disconnected);
        service.observe(NOW + 60).await;
        assert_eq!(kinds(&service).await, ["exit_down"]);

        service.driver().set_exit_status(&id, ExitStatus::Connected);
        service.observe(NOW + 90).await;
        assert_eq!(kinds(&service).await, ["exit_down", "exit_up"]);
        let last = &service.events(None, 1).await.unwrap()[0];
        assert_eq!(last.object, "exit:wg1");
        assert_eq!(last.params["name"], "WireGuard");
    }

    #[tokio::test]
    async fn observe_returns_the_state_and_keeps_connected_since() {
        let service = service();
        let id = ExitId(EXIT.into());
        let since =
            |s: &Service<FakeDriver, FakeFetcher>| s.watch().connected_since.get(&id).copied();
        let state = service.observe(NOW).await.unwrap();
        assert_eq!(state.exits[0].id, id);
        assert_eq!(since(&service), Some(NOW));
        service.observe(NOW + 30).await;
        assert_eq!(since(&service), Some(NOW));

        service
            .driver()
            .set_exit_status(&id, ExitStatus::Connecting);
        service.observe(NOW + 60).await;
        assert_eq!(since(&service), None);
        service.driver().set_exit_status(&id, ExitStatus::Connected);
        service.observe(NOW + 90).await;
        assert_eq!(since(&service), Some(NOW + 90));

        service
            .driver()
            .fail_next(FakeOp::Read, DriverError::Unavailable("down".into()));
        assert!(service.observe(NOW + 120).await.is_none());
    }

    #[tokio::test]
    async fn router_loss_is_written_once() {
        let service = service();
        for _ in 0..3 {
            service
                .driver()
                .fail_next(FakeOp::Read, DriverError::Unavailable("down".into()));
            service.observe(NOW).await;
        }
        assert_eq!(kinds(&service).await, ["router_lost"]);

        service.observe(NOW).await;
        assert_eq!(kinds(&service).await, ["router_lost", "router_back"]);
        let events = service.events(Some("router".into()), 10).await.unwrap();
        assert_eq!(events.len(), 2);
        assert!(events[1].text.ends_with("down"), "{}", events[1].text);
    }

    #[tokio::test]
    async fn vpn_secret_never_reaches_the_journal() {
        let service = service();
        let vpn = || NewVpn::OpenVpn {
            name: "Работа".into(),
            config: "remote secret-host.example 1194 PRIVATE-CONFIG-LINE".into(),
            user: "svc-user".into(),
            password: "hunter2-password".into(),
        };
        service.driver().fail_next(
            FakeOp::CreateVpn,
            DriverError::Rejected("PRIVATE-CONFIG-LINE hunter2-password".into()),
        );
        assert!(service.create_vpn(vpn(), NOW).await.is_err());
        service.create_vpn(vpn(), NOW).await.unwrap();

        let events = service.events(None, 10).await.unwrap();
        assert_eq!(events.len(), 2);
        let dump = format!("{events:?}");
        for secret in ["PRIVATE-CONFIG-LINE", "hunter2", "svc-user", "secret-host"] {
            assert!(!dump.contains(secret), "{secret} leaked");
        }
        assert_eq!(events[1].level, Level::Error);
        assert_eq!(events[0].level, Level::Info);
        assert_eq!(kinds(&service).await, ["vpn_create_failed", "vpn_created"]);
    }

    #[tokio::test]
    async fn observe_reuses_fresh_state() {
        let service = service();
        service.state(NOW).await.unwrap();
        let reads = service.driver().read_count();
        service.observe(NOW + 3).await;
        assert_eq!(service.driver().read_count(), reads);
        service.observe(NOW + 6).await;
        assert_eq!(service.driver().read_count(), reads + 1);
    }

    fn event_of(events: &[Event], kind: &str) -> usize {
        events.iter().filter(|e| e.kind == kind).count()
    }

    #[tokio::test]
    async fn delete_vpn_failure_is_journaled() {
        let service = service();
        service.driver().fail_next(
            FakeOp::DeleteVpn,
            DriverError::Rejected("PRIVATE router reply".into()),
        );
        let id = ExitId(EXIT.into());
        assert!(service.delete_vpn(&id, NOW).await.is_err());

        let events = service.events(None, 10).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "vpn_delete_failed");
        assert_eq!(events[0].level, Level::Error);
        assert_eq!(events[0].object, "exit:wg1");
        assert!(!format!("{events:?}").contains("PRIVATE"));
    }

    #[tokio::test]
    async fn in_use_is_not_journaled() {
        let service = service();
        service
            .store()
            .write(|repo| {
                let group = repo.save_group_draft(
                    None,
                    "Дом".into(),
                    Members::some([NetworkId("lan".into())], []).unwrap(),
                )?;
                let destination = Destination {
                    id: DestinationId(0),
                    name: "Работа".into(),
                    kind: DestinationKind::Addresses,
                    domains: Vec::new(),
                    list_url: None,
                    ports: Ports::default(),
                    resolvers: Vec::new(),
                    internal: false,
                    read_only: None,
                    groups: BTreeSet::from([group]),
                    exits: vec![ExitId(EXIT.into())],
                    enabled: true,
                    kill_switch: true,
                };
                repo.save_destination_draft(None, destination, Vec::new())?;
                Ok(())
            })
            .await
            .unwrap();
        let result = service.delete_vpn(&ExitId(EXIT.into()), NOW).await;
        assert!(matches!(result, Err(CoreError::InUse(_))));
        assert!(service.events(None, 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn toggle_failure_is_journaled() {
        let service = service();
        let id = ExitId(EXIT.into());
        for enabled in [false, true] {
            service.state(NOW).await.unwrap();
            service.driver().fail_next(
                FakeOp::SetExit,
                DriverError::Rejected("PRIVATE router reply".into()),
            );
            assert!(service.set_exit_enabled(&id, enabled, NOW).await.is_err());
        }
        let events = service.events(None, 10).await.unwrap();
        assert_eq!(event_of(&events, "exit_toggle_failed"), 2);
        assert!(events.iter().all(|e| e.level == Level::Error));
        let texts: Vec<&str> = events.iter().map(|e| e.text.as_str()).collect();
        assert!(texts.contains(&"Could not disable exit \"WireGuard\""));
        assert!(texts.contains(&"Could not enable exit \"WireGuard\""));
        assert!(!format!("{events:?}").contains("PRIVATE"));
    }
}
