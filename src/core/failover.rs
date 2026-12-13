//! VPN failover (spec §5): an applied destination with several exits keeps
//! its rule on the first connected one, and returns higher up once that one
//! has stayed connected for [`RETURN_AFTER`].

use std::collections::BTreeMap;

use super::{
    Service,
    events::{self, kind},
    plan::{self, DestinationEntry, EffectiveModel},
};
use crate::{
    driver::{Capabilities, DriverError, ExitStatus, RouterDriver, RouterState},
    fetch::Fetcher,
    model::{DestinationId, ExitId, Level, Timestamp},
};

/// How long an exit higher up must stay connected before the rule returns to it.
pub const RETURN_AFTER: Timestamp = 180;

/// What a destination's rule does this tick.
#[derive(Debug, PartialEq)]
enum Step {
    Stay,
    Switch(ExitId),
    AllDown,
    /// The rule is on an exit that is not in the list: left to the plan.
    Foreign,
}

/// The step for a rule on `current` (F3): off a down exit to the first
/// connected one; up to an earlier exit connected for `RETURN_AFTER`; an exit
/// not in `exits` is left to the plan.
fn step(
    exits: &[ExitId],
    current: &ExitId,
    state: &RouterState,
    since: &BTreeMap<ExitId, Timestamp>,
    now: Timestamp,
) -> Step {
    let connected = |id: &ExitId| {
        state
            .exits
            .iter()
            .any(|e| e.id == *id && e.status == ExitStatus::Connected)
    };
    let Some(position) = exits.iter().position(|e| e == current) else {
        return Step::Foreign;
    };
    if !connected(current) {
        return exits
            .iter()
            .find(|e| connected(e))
            .map_or(Step::AllDown, |e| Step::Switch(e.clone()));
    }
    let settled = |id: &ExitId| since.get(id).is_some_and(|&at| now - at >= RETURN_AFTER);
    exits[..position]
        .iter()
        .find(|e| connected(e) && settled(e))
        .map_or(Step::Stay, |e| Step::Switch(e.clone()))
}

/// What one failover pass judges every destination against.
struct Pass<'a> {
    now: Timestamp,
    state: &'a RouterState,
    model: &'a EffectiveModel,
    caps: &'a Capabilities,
    since: &'a BTreeMap<ExitId, Timestamp>,
}

/// Whether the destination takes part in failover: applied, enabled, writable
/// and with several exits.
fn eligible(entry: &DestinationEntry) -> bool {
    entry
        .stored
        .applied
        .as_ref()
        .is_some_and(|d| d.exits.len() >= 2 && d.enabled && d.read_only.is_none())
}

/// The driver says the change was not made: refused, raced or not writable.
/// Otherwise it may have gone through.
fn wrote_nothing(error: &DriverError) -> bool {
    matches!(
        error,
        DriverError::Rejected(_) | DriverError::Conflict | DriverError::Unsupported(_)
    )
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    /// Moves the rules of applied destinations with several exits by `state`
    /// (F2–F4), one destination after another, under the write lock. Only the
    /// rule's exit is written, and only while the rest of the live rule is the
    /// applied state. Every switch and refusal is journaled; the driver's text
    /// goes to stderr only. Without a destination with several exits it
    /// returns before taking the lock.
    pub async fn failover(&self, now: Timestamp, state: &RouterState) {
        match self.store.read(EffectiveModel::load).await {
            Ok(model) if model.destinations.values().any(eligible) => {}
            Ok(model) => {
                self.forget_ineligible(&model);
                return;
            }
            Err(error) => {
                eprintln!("failover: {error}");
                return;
            }
        }
        let guard = self.lock_write().await;
        // A pass that moved no rule must not tell later steps of this look
        // that the router changed under their read: drift would skip every look.
        if !self.failover_locked(now, state).await {
            guard.release_unwritten();
        }
    }

    /// The pass under the write lock. Returns whether the router was written.
    async fn failover_locked(&self, now: Timestamp, state: &RouterState) -> bool {
        // The peek above held no lock, so an apply or edit may have changed
        // the model since: judge on a fresh load.
        let model = match self.store.read(EffectiveModel::load).await {
            Ok(model) => model,
            Err(error) => {
                eprintln!("failover: {error}");
                return false;
            }
        };
        let caps = self.driver.capabilities();
        let (since, read_at_write) = {
            let watch = self.watch();
            (watch.connected_since.clone(), watch.read_at_write)
        };
        // A write that finished after `state` was read may have changed the
        // rules: a conflict or a switch judged on `state` could be false.
        if self.write_count() != read_at_write {
            self.forget_ineligible(&model);
            return false;
        }
        let pass = Pass {
            now,
            state,
            model: &model,
            caps: &caps,
            since: &since,
        };
        let mut wrote = false;
        for (&id, entry) in &model.destinations {
            wrote |= self.failover_one(&pass, id, entry).await;
        }
        self.forget_ineligible(&model);
        if wrote {
            self.refresh();
        }
        wrote
    }

    /// Drops the watch notes of destinations that no longer take part, so
    /// that a returning one is judged and journaled afresh.
    fn forget_ineligible(&self, model: &EffectiveModel) {
        let keep = |id: &DestinationId| model.destinations.get(id).is_some_and(eligible);
        let mut watch = self.watch();
        watch.all_down.retain(keep);
        watch.conflicts.retain(keep);
    }

    /// One destination's pass. Returns whether the router was written.
    async fn failover_one(
        &self,
        pass: &Pass<'_>,
        id: DestinationId,
        entry: &DestinationEntry,
    ) -> bool {
        let Pass {
            now,
            state,
            model,
            caps,
            since,
        } = *pass;
        let Some(destination) = entry.stored.applied.as_ref().filter(|_| eligible(entry)) else {
            return false;
        };
        let (Some(rule_id), Some(live)) = (&entry.rule_id, plan::live_rule(entry, state)) else {
            return false;
        };
        let exit_name = |id: &ExitId| {
            let exit = state.exits.iter().find(|e| e.id == *id);
            exit.map_or_else(|| id.0.clone(), |e| e.name.clone())
        };
        let name = destination.name.as_str();
        let object = format!("destination:{}", id.0);
        let params = || events::params(Some(name), None);

        let step = step(&destination.exits, &live.exit, state, since, now);
        if step == Step::AllDown {
            let news = self.watch().all_down.insert(id);
            if news {
                let text = format!("\"{name}\": all exits are down");
                self.record(
                    now,
                    Level::Warn,
                    kind::EXITS_ALL_DOWN,
                    &object,
                    params(),
                    text,
                )
                .await;
            }
            return false;
        }
        if step != Step::Foreign {
            let back = self.watch().all_down.remove(&id);
            if back {
                let text = format!("\"{name}\": an exit is available again");
                self.record(now, Level::Info, kind::EXITS_BACK, &object, params(), text)
                    .await;
            }
        }

        if step == Step::Stay
            && destination.exits.contains(&live.exit)
            && entry.active_exit.as_ref() != Some(&live.exit)
        {
            // The rule was moved outside UniFork to one of its exits.
            let active = live.exit.clone();
            let saved = self
                .store
                .write(move |repo| repo.set_active_exit(id, Some(&active)))
                .await;
            if let Err(error) = saved {
                eprintln!(
                    "failover: destination {}: active exit not kept: {error}",
                    id.0
                );
            }
        }

        let in_conflict = self.watch().conflicts.contains(&id);
        let matches = (matches!(step, Step::Switch(_)) || in_conflict)
            .then(|| plan::matches_applied(model, state, caps, id));
        if matches == Some(true) {
            self.watch().conflicts.remove(&id);
        }
        let Step::Switch(to) = step else {
            return false;
        };
        if matches != Some(true) {
            let news = self.watch().conflicts.insert(id);
            if news {
                let text = format!(
                    "\"{name}\": the rule was changed on the router, the exit was not switched"
                );
                self.record(
                    now,
                    Level::Warn,
                    kind::SWITCH_CONFLICT,
                    &object,
                    params(),
                    text,
                )
                .await;
            }
            return false;
        }

        let mut rule = live.clone();
        rule.exit = to.clone();
        if let Err(error) = self
            .driver
            .update_rule(rule_id, &rule, &live.revision)
            .await
        {
            eprintln!("failover: destination {}: {error}", id.0);
            let text = format!("\"{name}\": could not switch the exit");
            self.record(
                now,
                Level::Error,
                kind::SWITCH_FAILED,
                &object,
                params(),
                text,
            )
            .await;
            // A refusal leaves the router as it was read: the look stays valid.
            return !wrote_nothing(&error);
        }
        let active = to.clone();
        let saved = self
            .store
            .write(move |repo| repo.set_active_exit(id, Some(&active)))
            .await;
        if let Err(error) = saved {
            eprintln!(
                "failover: destination {}: active exit not saved: {error}",
                id.0
            );
        }
        let (from, to) = (exit_name(&live.exit), exit_name(&to));
        let mut params = params();
        params.insert("from".into(), from.clone());
        params.insert("to".into(), to.clone());
        let text = format!("\"{name}\": exit \"{from}\" → \"{to}\"");
        self.record(now, Level::Info, kind::EXIT_SWITCHED, &object, params, text)
            .await;
        true
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{
        driver::{
            ExitKind, ExitStatus, RouterExit, RouterNetwork, RouterRule, RuleTarget,
            fake::{FakeDriver, FakeOp},
        },
        fetch::fake::FakeFetcher,
        model::{
            AddressEntry, AddressValue, Destination, DestinationId, DestinationKind, ExitId,
            GroupId, Members, NetworkId, Origin, Ports, RuleId,
        },
        store::{Draft, Entity, Repo, Store, StoreError},
    };

    const T0: Timestamp = 1_800_000_000;
    const A: &str = "wg-a";
    const B: &str = "wg-b";

    type Core = Service<FakeDriver, FakeFetcher>;

    fn members(networks: &[&str]) -> Members {
        Members::some(networks.iter().map(|n| NetworkId((*n).into())), []).unwrap()
    }

    fn exit(id: &str, name: &str) -> RouterExit {
        RouterExit {
            id: ExitId(id.into()),
            name: name.into(),
            kind: ExitKind::WireGuard,
            enabled: true,
            status: ExitStatus::Connected,
            addresses: Vec::new(),
            peer: None,
            server: None,
        }
    }

    fn network(id: &str) -> RouterNetwork {
        RouterNetwork {
            id: NetworkId(id.into()),
            name: id.into(),
            subnet: None,
            vlan: None,
            dhcp_dns: Vec::new(),
            local: true,
        }
    }

    fn address(text: &str) -> AddressEntry {
        AddressEntry {
            value: AddressValue::parse(text).unwrap(),
            origin: Origin::Manual,
            comment: String::new(),
            first_seen: 0,
            last_confirmed: 0,
            watch_domain: None,
        }
    }

    fn rule(id: &str, name: &str, value: &str, enabled: bool) -> RouterRule {
        RouterRule {
            id: Some(RuleId(id.into())),
            name: name.into(),
            enabled,
            kill_switch: true,
            sources: members(&["lan"]),
            target: RuleTarget::Addresses {
                values: vec![AddressValue::parse(value).unwrap()],
                ports: Ports::default(),
            },
            exit: ExitId(A.into()),
            revision: String::new(),
        }
    }

    fn destination(name: &str, group: GroupId, exits: &[&str]) -> Destination {
        Destination {
            id: DestinationId(0),
            name: name.into(),
            kind: DestinationKind::Addresses,
            domains: Vec::new(),
            list_url: None,
            ports: Ports::default(),
            resolvers: Vec::new(),
            internal: false,
            read_only: None,
            groups: BTreeSet::from([group]),
            exits: exits.iter().map(|e| ExitId((*e).into())).collect(),
            enabled: true,
            kill_switch: true,
        }
    }

    fn applied(
        repo: &Repo,
        d: Destination,
        value: &str,
        rule: &str,
    ) -> Result<DestinationId, StoreError> {
        let id = repo.save_destination_draft(None, d, vec![address(value)])?;
        repo.promote(Entity::Destination(id))?;
        repo.set_destination_rule(id, Some(&RuleId(rule.into())))?;
        repo.set_active_exit(id, Some(&ExitId(A.into())))?;
        Ok(id)
    }

    /// «Работа» (rule r1) from group «Дом» (lan) through exits [A, B], on A;
    /// both exits connected and seen by a first `observe` at `T0`.
    async fn service() -> (Core, GroupId, DestinationId) {
        let driver = FakeDriver::new(RouterState {
            networks: vec![network("lan"), network("guest")],
            clients: Vec::new(),
            exits: vec![exit(A, "Альфа"), exit(B, "Бета")],
            rules: vec![rule("r1", "Работа", "192.0.2.1", true)],
        });
        let service = Service::new(driver, FakeFetcher::new(), Store::open_memory());
        let (g, d) = service
            .store()
            .write(|repo| {
                let g = repo.save_group_draft(None, "Дом".into(), members(&["lan"]))?;
                repo.promote(Entity::Group(g))?;
                let d = applied(repo, destination("Работа", g, &[A, B]), "192.0.2.1", "r1")?;
                Ok((g, d))
            })
            .await
            .unwrap();
        tick(&service, T0).await;
        (service, g, d)
    }

    async fn tick(service: &Core, now: Timestamp) {
        if let Some(state) = service.observe(now).await {
            service.failover(now, &state).await;
        }
    }

    fn set(service: &Core, exit: &str, status: ExitStatus) {
        service
            .driver()
            .set_exit_status(&ExitId(exit.into()), status);
    }

    fn live(service: &Core, id: &str) -> RouterRule {
        let rules = service.driver().state().rules;
        rules
            .into_iter()
            .find(|r| r.id == Some(RuleId(id.into())))
            .unwrap()
    }

    fn live_exit(service: &Core) -> String {
        live(service, "r1").exit.0
    }

    async fn count(service: &Core, kind: &str) -> usize {
        let events = service.events(None, 1000).await.unwrap();
        events.iter().filter(|e| e.kind == kind).count()
    }

    async fn active_exit(service: &Core, d: DestinationId) -> Option<ExitId> {
        service
            .store()
            .read(move |repo| repo.active_exit(d))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn switches_when_the_active_exit_goes_down() {
        let (service, _, d) = service().await;
        let before = live(&service, "r1");
        set(&service, A, ExitStatus::Disconnected);
        tick(&service, T0 + 30).await;

        let after = live(&service, "r1");
        assert_eq!(after.exit, ExitId(B.into()));
        let unchanged = RouterRule {
            exit: ExitId(B.into()),
            revision: after.revision.clone(),
            ..before
        };
        assert_eq!(after, unchanged);
        assert_eq!(active_exit(&service, d).await, Some(ExitId(B.into())));
        assert_eq!(count(&service, "exit_switched").await, 1);
        let event = &service.events(None, 1).await.unwrap()[0];
        assert_eq!(event.kind, "exit_switched");
        assert_eq!(event.object, format!("destination:{}", d.0));
        assert_eq!(event.params["name"], "Работа");
        assert_eq!(event.params["from"], "Альфа");
        assert_eq!(event.params["to"], "Бета");

        tick(&service, T0 + 60).await;
        assert_eq!(count(&service, "exit_switched").await, 1);
    }

    #[tokio::test]
    async fn quiet_after_a_write_since_the_read() {
        let (service, _, d) = service().await;
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.sources = members(&["guest"]));
        set(&service, A, ExitStatus::Disconnected);
        let state = service.observe(T0 + 30).await.unwrap();
        // A write that holds the lock between the read and the failover.
        drop(service.lock_write().await);
        let before = service.driver().state().rules;
        service.failover(T0 + 30, &state).await;
        assert_eq!(service.driver().state().rules, before);
        assert_eq!(count(&service, "switch_conflict").await, 0);
        assert_eq!(count(&service, "switch_failed").await, 0);
        assert_eq!(active_exit(&service, d).await, Some(ExitId(A.into())));

        // The next tick judges afresh: the rule was changed, so a conflict.
        tick(&service, T0 + 60).await;
        assert_eq!(count(&service, "switch_conflict").await, 1);
    }

    #[tokio::test]
    async fn next_tick_switches_after_a_write_since_the_read() {
        let (service, _, d) = service().await;
        set(&service, A, ExitStatus::Disconnected);
        let state = service.observe(T0 + 30).await.unwrap();
        drop(service.lock_write().await);
        service.failover(T0 + 30, &state).await;
        assert_eq!(live_exit(&service), A);
        assert_eq!(count(&service, "exit_switched").await, 0);

        tick(&service, T0 + 60).await;
        assert_eq!(live_exit(&service), B);
        assert_eq!(active_exit(&service, d).await, Some(ExitId(B.into())));
        assert_eq!(count(&service, "exit_switched").await, 1);
    }

    #[tokio::test]
    async fn stored_active_exit_follows_the_live_rule() {
        let (service, _, d) = service().await;
        service
            .store()
            .write(move |repo| repo.set_active_exit(d, Some(&ExitId(B.into()))))
            .await
            .unwrap();
        let before = service.driver().state().rules;
        tick(&service, T0 + 30).await;
        assert_eq!(active_exit(&service, d).await, Some(ExitId(A.into())));
        assert_eq!(service.driver().state().rules, before);
        assert_eq!(service.events(None, 100).await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn all_down_writes_nothing_and_one_event() {
        let (service, _, _) = service().await;
        let before = live(&service, "r1");
        set(&service, A, ExitStatus::Disconnected);
        set(&service, B, ExitStatus::Connecting);
        for n in 1..=3 {
            tick(&service, T0 + 30 * n).await;
        }
        assert_eq!(live(&service, "r1"), before);
        assert_eq!(count(&service, "exits_all_down").await, 1);

        set(&service, B, ExitStatus::Connected);
        tick(&service, T0 + 120).await;
        assert_eq!(live_exit(&service), B);
        assert_eq!(count(&service, "exits_back").await, 1);
        assert_eq!(count(&service, "exit_switched").await, 1);
    }

    #[tokio::test]
    async fn return_waits_for_continuous_180_s() {
        let (service, _, d) = service().await;
        set(&service, A, ExitStatus::Disconnected);
        tick(&service, T0 + 30).await;
        assert_eq!(live_exit(&service), B);

        let t = T0 + 60;
        set(&service, A, ExitStatus::Connected);
        tick(&service, t).await;
        tick(&service, t + RETURN_AFTER - 1).await;
        assert_eq!(live_exit(&service), B);
        tick(&service, t + RETURN_AFTER).await;
        assert_eq!(live_exit(&service), A);
        assert_eq!(active_exit(&service, d).await, Some(ExitId(A.into())));

        // A flaps: up at t, down at t+100, up at t+120.
        set(&service, A, ExitStatus::Disconnected);
        let t = t + RETURN_AFTER + 30;
        tick(&service, t - 10).await;
        assert_eq!(live_exit(&service), B);
        set(&service, A, ExitStatus::Connected);
        tick(&service, t).await;
        set(&service, A, ExitStatus::Disconnected);
        tick(&service, t + 100).await;
        set(&service, A, ExitStatus::Connected);
        tick(&service, t + 120).await;
        tick(&service, t + 180).await;
        tick(&service, t + 299).await;
        assert_eq!(live_exit(&service), B);
        tick(&service, t + 300).await;
        assert_eq!(live_exit(&service), A);
    }

    #[tokio::test]
    async fn switch_refused_when_rule_changed_outside() {
        let (service, _, d) = service().await;
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.sources = members(&["guest"]));
        let before = live(&service, "r1");
        set(&service, A, ExitStatus::Disconnected);
        for n in 1..=3 {
            tick(&service, T0 + 30 * n).await;
        }
        assert_eq!(live(&service, "r1"), before);
        assert_eq!(active_exit(&service, d).await, Some(ExitId(A.into())));
        assert_eq!(count(&service, "switch_conflict").await, 1);
        assert_eq!(count(&service, "exit_switched").await, 0);
    }

    #[tokio::test]
    async fn single_exit_disabled_and_read_only_are_left_alone() {
        let driver = FakeDriver::new(RouterState {
            networks: vec![network("lan")],
            clients: Vec::new(),
            exits: vec![exit(A, "Альфа"), exit(B, "Бета")],
            rules: vec![
                rule("r1", "Один", "192.0.2.1", true),
                rule("r2", "Выключено", "192.0.2.2", false),
                rule("r3", "Чужое", "192.0.2.3", true),
            ],
        });
        let service = Service::new(driver, FakeFetcher::new(), Store::open_memory());
        service
            .store()
            .write(|repo| {
                let g = repo.save_group_draft(None, "Дом".into(), members(&["lan"]))?;
                repo.promote(Entity::Group(g))?;
                applied(repo, destination("Один", g, &[A]), "192.0.2.1", "r1")?;
                let off = Destination {
                    enabled: false,
                    ..destination("Выключено", g, &[A, B])
                };
                applied(repo, off, "192.0.2.2", "r2")?;
                let foreign = Destination {
                    read_only: Some("other rule type".into()),
                    ..destination("Чужое", g, &[A, B])
                };
                applied(repo, foreign, "192.0.2.3", "r3")?;
                Ok(())
            })
            .await
            .unwrap();
        tick(&service, T0).await;
        let before = service.driver().state().rules;
        set(&service, A, ExitStatus::Disconnected);
        tick(&service, T0 + 30).await;
        assert_eq!(service.driver().state().rules, before);
        assert_eq!(count(&service, "exits_all_down").await, 0);
    }

    #[tokio::test]
    async fn draft_does_not_block_switching() {
        let (service, g, d) = service().await;
        service
            .store()
            .write(move |repo| {
                let draft = Destination {
                    id: d,
                    ..destination("Работа 2", g, &[A, B])
                };
                repo.save_destination_draft(Some(d), draft, vec![address("192.0.2.1")])?;
                Ok(())
            })
            .await
            .unwrap();
        set(&service, A, ExitStatus::Disconnected);
        tick(&service, T0 + 30).await;

        let after = live(&service, "r1");
        assert_eq!(after.exit, ExitId(B.into()));
        assert_eq!(after.name, "Работа");
        let stored = service
            .store()
            .read(|repo| repo.destinations())
            .await
            .unwrap();
        let draft = stored.iter().find_map(|s| match &s.draft {
            Some(Draft::Upsert(draft)) if draft.id == d => Some(draft.name.clone()),
            _ => None,
        });
        assert_eq!(draft.as_deref(), Some("Работа 2"));
    }

    #[tokio::test]
    async fn apply_after_switch_keeps_the_live_exit() {
        let (service, g, _) = service().await;
        set(&service, A, ExitStatus::Disconnected);
        tick(&service, T0 + 30).await;
        assert_eq!(live_exit(&service), B);

        service
            .store()
            .write(move |repo| {
                repo.save_group_draft(Some(g), "Дом".into(), members(&["lan", "guest"]))?;
                Ok(())
            })
            .await
            .unwrap();
        service.plan(T0 + 40).await.unwrap();
        service.apply(&BTreeSet::new(), T0 + 40).await.unwrap();

        let after = live(&service, "r1");
        assert_eq!(after.sources, members(&["lan", "guest"]));
        assert_eq!(after.exit, ExitId(B.into()));
    }

    #[tokio::test]
    async fn switch_driver_error_is_journaled_without_text() {
        let (service, _, d) = service().await;
        service.driver().fail_next(
            FakeOp::Update,
            DriverError::Rejected("PRIVATE router reply".into()),
        );
        set(&service, A, ExitStatus::Disconnected);
        tick(&service, T0 + 30).await;

        assert_eq!(live_exit(&service), A);
        assert_eq!(active_exit(&service, d).await, Some(ExitId(A.into())));
        assert_eq!(count(&service, "switch_failed").await, 1);
        let events = service.events(None, 1000).await.unwrap();
        assert!(!format!("{events:?}").contains("PRIVATE"));
    }

    #[tokio::test]
    async fn a_refused_switch_leaves_the_router_look_valid_an_unsure_one_does_not() {
        for (error, wrote) in [
            (DriverError::Rejected("no".into()), false),
            (DriverError::Conflict, false),
            (DriverError::Unavailable("timeout".into()), true),
            (DriverError::Unverified("read-back".into()), true),
        ] {
            let (service, _, _) = service().await;
            service.driver().fail_next(FakeOp::Update, error.clone());
            set(&service, A, ExitStatus::Disconnected);
            let state = service.observe(T0 + 30).await.unwrap();
            let before = service.write_count();

            service.failover(T0 + 30, &state).await;

            assert_eq!(live_exit(&service), A);
            assert_eq!(service.write_count() != before, wrote, "{error}");
        }
    }

    #[tokio::test]
    async fn foreign_exit_keeps_all_down() {
        let (service, _, _) = service().await;
        set(&service, A, ExitStatus::Disconnected);
        set(&service, B, ExitStatus::Connecting);
        tick(&service, T0 + 30).await;
        assert_eq!(count(&service, "exits_all_down").await, 1);

        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.exit = ExitId("wg-c".into()));
        tick(&service, T0 + 60).await;
        assert_eq!(count(&service, "exits_back").await, 0);
        assert_eq!(live_exit(&service), "wg-c");

        // Still all down for the destination: no second event either.
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.exit = ExitId(A.into()));
        tick(&service, T0 + 90).await;
        assert_eq!(count(&service, "exits_all_down").await, 1);
    }

    #[tokio::test]
    async fn ineligible_destinations_leave_watch() {
        let (service, g, d) = service().await;
        set(&service, A, ExitStatus::Disconnected);
        set(&service, B, ExitStatus::Connecting);
        tick(&service, T0 + 30).await;
        assert_eq!(count(&service, "exits_all_down").await, 1);

        let toggle = |enabled: bool| {
            let draft = Destination {
                id: d,
                enabled,
                ..destination("Работа", g, &[A, B])
            };
            service.store().write(move |repo| {
                repo.save_destination_draft(Some(d), draft, vec![address("192.0.2.1")])?;
                repo.promote(Entity::Destination(d))
            })
        };
        toggle(false).await.unwrap();
        tick(&service, T0 + 60).await;
        toggle(true).await.unwrap();
        tick(&service, T0 + 90).await;
        assert_eq!(count(&service, "exits_all_down").await, 2);
    }

    /// A destination with one exit and a held write lock, or with two.
    async fn held_lock_wait(exits: &[&str]) -> bool {
        let driver = FakeDriver::new(RouterState {
            networks: vec![network("lan")],
            clients: Vec::new(),
            exits: vec![exit(A, "Альфа"), exit(B, "Бета")],
            rules: vec![rule("r1", "Один", "192.0.2.1", true)],
        });
        let service = Service::new(driver, FakeFetcher::new(), Store::open_memory());
        let exits: Vec<String> = exits.iter().map(ToString::to_string).collect();
        service
            .store()
            .write(move |repo| {
                let g = repo.save_group_draft(None, "Дом".into(), members(&["lan"]))?;
                repo.promote(Entity::Group(g))?;
                applied(
                    repo,
                    destination(
                        "Один",
                        g,
                        &exits.iter().map(String::as_str).collect::<Vec<_>>(),
                    ),
                    "192.0.2.1",
                    "r1",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let state = service.observe(T0).await.unwrap();
        let _held = service.lock_write().await;
        let done = tokio::time::timeout(
            std::time::Duration::from_millis(50),
            service.failover(T0, &state),
        )
        .await;
        done.is_err()
    }

    #[tokio::test]
    async fn no_lock_without_multi_exit() {
        assert!(!held_lock_wait(&[A]).await);
    }

    #[tokio::test]
    async fn lock_is_awaited_with_multi_exit() {
        assert!(held_lock_wait(&[A, B]).await);
    }
}
