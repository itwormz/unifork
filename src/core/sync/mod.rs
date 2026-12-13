//! Auto-sync: a new address version of a dynamic destination goes straight to
//! the router rule UniFork wrote for it, without the apply queue (D2). Only
//! when no draft touches the destination (D3), and only over a rule that is
//! still what UniFork wrote last.

mod choice;
mod drift;

pub use drift::{HandEdit, hand_edits};

use super::{
    CoreError, ItemResult, Service,
    apply::NOT_SAVED,
    plan::{
        DestinationEntry, EffectiveModel, desired_exit, desired_rule, hand_edit, is_dirty,
        over_limit, same_effect,
    },
    reason::Reason,
    source::SourceConfig,
};
use crate::{
    driver::{Capabilities, DriverError, RouterDriver, RouterRule, RouterState, RuleTarget},
    fetch::Fetcher,
    model::{
        DestinationId, ExitId, Group, Resolution, ResolutionId, ResolutionStatus, RuleId, Timestamp,
    },
    store::{Repo, Store, StoreError},
};

/// For a destination whose rule UniFork wrote: what the sync did to it.
/// `Applied` also when the rule already carried the new version and only the
/// record moved. Empty when there was nothing to sync.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub items: Vec<(DestinationId, ItemResult)>,
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    /// Writes the destination's Current version to the rule UniFork wrote for
    /// it, reading the router fresh. Holds the write lock, like `apply`.
    /// `now` is kept for the API; the cache is dropped afterwards either way.
    pub async fn sync_destination(
        &self,
        id: DestinationId,
        now: Timestamp,
    ) -> Result<SyncReport, CoreError> {
        let _guard = self.lock_write().await;
        let _ = now;
        let result = self.sync_one(id, None).await;
        self.refresh();
        Ok(result?.report(id))
    }

    /// Makes a version of the destination's effective config Current — a held
    /// one confirmed, a previous one rolled back to — and syncs it.
    pub async fn accept_resolution(
        &self,
        id: ResolutionId,
        now: Timestamp,
    ) -> Result<SyncReport, CoreError> {
        let _guard = self.lock_write().await;
        let _ = now;
        let accepted = self.store.write(move |repo| accept(repo, id)).await?;
        let result = match accepted {
            Some(destination) => self
                .sync_one(destination, None)
                .await
                .map(|s| s.report(destination)),
            None => Err(CoreError::OtherConfig),
        };
        self.refresh();
        result
    }

    /// `over_hand_edit`: the user chose to write the tracked version shown
    /// over the hand edit, as the rule was then; a later look is a conflict.
    /// An error before the router write is the call's; the write's own
    /// failure is the destination's, in `Synced::Failed`.
    async fn sync_one(
        &self,
        id: DestinationId,
        over_hand_edit: Option<&HandEdit>,
    ) -> Result<Synced, CoreError> {
        let model = self.store.read(EffectiveModel::load).await?;
        let Some(entry) = model.destinations.get(&id).filter(|e| written(e)) else {
            return Ok(Synced::Nothing);
        };
        // Over a hand edit go the addresses the applied state tracks, which
        // the notice showed, a draft or not: the draft waits for its apply,
        // and that apply waits for this choice.
        let current = match over_hand_edit {
            Some(_) => entry.applied_resolved.as_ref(),
            None => entry.resolved.as_ref(),
        };
        let Some(current) = current else {
            return Ok(Synced::Nothing);
        };
        if over_hand_edit.is_some_and(|edit| edit.tracked != current.id) {
            // Tracking moved on since the notice: show the new one first.
            return Ok(Synced::Moved);
        }
        if over_hand_edit.is_none() && is_dirty(&model, entry) {
            return Ok(Synced::Skipped(Reason::Draft));
        }
        let state = self.driver.read_state().await?;
        let caps = self.driver.capabilities();
        let over = over_hand_edit.map(|edit| edit.rule_revision.as_str());
        let result = match step(&model, &state, &caps, entry, current, over) {
            Step::Skip(reason) => Synced::Skipped(reason),
            Step::Moved => Synced::Moved,
            Step::Record => record(&self.store, id, current.id).await,
            Step::Write(rule_id, rule, revision) => {
                match self.driver.update_rule(&rule_id, &rule, &revision).await {
                    Ok(()) => record(&self.store, id, current.id).await,
                    Err(DriverError::Conflict) => Synced::Moved,
                    Err(e) => Synced::Failed(e.into()),
                }
            }
        };
        Ok(result)
    }
}

/// What a sync came to for one destination. The failure keeps its class: the
/// report flattens it to text, a choice on a hand edit answers with it.
enum Synced {
    /// No rule UniFork wrote, or no version to write.
    Nothing,
    Done,
    Skipped(Reason),
    /// The rule, or the tracked version, is not the one the sync was for.
    Moved,
    /// The router refused the write, or the record of it was not saved.
    Failed(CoreError),
}

impl Synced {
    fn report(self, id: DestinationId) -> SyncReport {
        let result = match self {
            Synced::Nothing => return SyncReport::default(),
            Synced::Done => ItemResult::Applied,
            Synced::Skipped(reason) => ItemResult::Skipped(vec![reason]),
            Synced::Moved => ItemResult::Conflict,
            Synced::Failed(CoreError::Store(e)) => ItemResult::Failed(format!("{NOT_SAVED}: {e}")),
            Synced::Failed(e) => ItemResult::Failed(e.to_string()),
        };
        SyncReport {
            items: vec![(id, result)],
        }
    }
}

/// The destination of version `id`, once that version is Current; `None` when
/// the version belongs to another config than the destination's effective one.
fn accept(repo: &Repo, id: ResolutionId) -> Result<Option<DestinationId>, StoreError> {
    let version = repo
        .resolution(id)?
        .ok_or_else(|| StoreError::NotFound(format!("resolutions #{}", id.0)))?;
    let model = EffectiveModel::load(repo)?;
    let config = model
        .destinations
        .get(&version.destination)
        .and_then(|d| d.stored.effective())
        .and_then(SourceConfig::of);
    if config.map(|c| c.hash()) != Some(version.config_hash) {
        return Ok(None);
    }
    if version.status != ResolutionStatus::Current {
        repo.make_current(id)?;
    }
    Ok(Some(version.destination))
}

/// An applied destination that has a rule on the router.
fn written(entry: &DestinationEntry) -> bool {
    entry.rule_id.is_some() && entry.stored.applied.is_some()
}

/// Dynamic destinations whose written rule lags behind the Current version and
/// that no draft holds back: a retry after a router outage, discarded drafts or a
/// reverted external edit. Reads the model only.
pub(super) fn pending_sync(model: &EffectiveModel) -> Vec<DestinationId> {
    model
        .destinations
        .iter()
        .filter(|(_, entry)| {
            let Some(current) = &entry.resolved else {
                return false;
            };
            written(entry)
                && !is_dirty(model, entry)
                && entry.synced.as_ref().map(|v| v.id) != Some(current.id)
        })
        .map(|(&id, _)| id)
        .collect()
}

/// The tracked version the router's rule of `id` already holds while the
/// record says another: a write that went through and whose record was not
/// saved. Only the record is left to do.
fn unrecorded(
    model: &EffectiveModel,
    state: &RouterState,
    caps: &Capabilities,
    id: DestinationId,
) -> Option<ResolutionId> {
    let entry = model.destinations.get(&id).filter(|e| written(e))?;
    let current = entry.applied_resolved.as_ref()?;
    if entry.synced.as_ref().map(|v| v.id) == Some(current.id) {
        return None;
    }
    let holds = matches!(step(model, state, caps, entry, current, None), Step::Record);
    holds.then_some(current.id)
}

/// What the destination's rule needs.
enum Step {
    Skip(Reason),
    /// The rule is no longer the revision the user decided on.
    Moved,
    /// The router already has the version; only the record moves.
    Record,
    /// Update the rule, expecting the revision.
    Write(RuleId, Box<RouterRule>, String),
}

/// Compares the destination's router rule with the rule its synced version
/// gives (the expected one) and with the rule `current` gives (the desired
/// one). Drafts are ruled out, so the applied destination and groups are the
/// effective ones. The exit stays the live rule's while it is in the list:
/// a sync changes addresses only. `over_hand_edit` writes the addresses over
/// the rule of that revision and keeps the rest of the rule as it is.
fn step(
    model: &EffectiveModel,
    state: &RouterState,
    caps: &Capabilities,
    entry: &DestinationEntry,
    current: &Resolution,
    over_hand_edit: Option<&str>,
) -> Step {
    let (Some(destination), Some(rule_id)) = (entry.stored.applied.as_ref(), &entry.rule_id) else {
        return Step::Skip(Reason::NeedsQueue);
    };
    let groups: Vec<&Group> = destination
        .groups
        .iter()
        .filter_map(|g| model.groups.get(g)?.applied.as_ref())
        .collect();
    let Some(live) = state.rules.iter().find(|r| r.id.as_ref() == Some(rule_id)) else {
        return Step::Skip(Reason::ChangedOnRouter);
    };
    // A choice about an older look of the rule is told before anything else.
    if over_hand_edit.is_some_and(|revision| live.revision != revision) {
        return Step::Moved;
    }
    let exit: Option<ExitId> = if destination.exits.contains(&live.exit) {
        Some(live.exit.clone())
    } else {
        desired_exit(destination, Some(live), state)
    };
    let (Some(exit), false) = (exit, groups.is_empty()) else {
        return Step::Skip(Reason::NeedsQueue);
    };
    let manual = &entry.applied_addresses;
    let rule_for = |version| desired_rule(destination, &groups, manual, Some(version), &exit);
    let desired = match rule_for(current) {
        Ok(desired) => desired,
        Err(reason) => return Step::Skip(reason),
    };
    if let Some(reason) = over_limit(&desired.target, caps) {
        return Step::Skip(reason);
    }
    if over_hand_edit.is_some() {
        // Only the addresses go back: whatever else the rule holds now is
        // drift's to take in.
        let (RuleTarget::Addresses { ports, .. }, RuleTarget::Addresses { values, .. }) =
            (&live.target, desired.target)
        else {
            return Step::Skip(Reason::ChangedOnRouter);
        };
        let rule = RouterRule {
            target: RuleTarget::Addresses {
                values,
                ports: ports.clone(),
            },
            ..live.clone()
        };
        return Step::Write(rule_id.clone(), Box::new(rule), live.revision.clone());
    }
    if same_effect(&desired, live) {
        return Step::Record;
    }
    // Only a version of the same config tells what UniFork wrote for this one.
    let synced = entry.synced.as_ref();
    let synced = synced.filter(|v| v.config_hash == current.config_hash);
    let Some(expected) = synced.and_then(|v| rule_for(v).ok()) else {
        return Step::Skip(Reason::NeedsQueue);
    };
    if !same_effect(&expected, live) {
        // A hand edit of the addresses waits for the user's choice and is
        // journaled by drift; any other change is the sync's to report.
        return Step::Skip(if hand_edit(entry, live).is_some() {
            Reason::HandEdit
        } else {
            Reason::ChangedOnRouter
        });
    }
    let rule = RouterRule {
        id: Some(rule_id.clone()),
        name: live.name.clone(),
        ..desired
    };
    Step::Write(rule_id.clone(), Box::new(rule), live.revision.clone())
}

async fn record(store: &Store, id: DestinationId, version: ResolutionId) -> Synced {
    let saved = store
        .write(move |repo| repo.set_destination_synced(id, Some(version)))
        .await;
    match saved {
        Ok(()) => Synced::Done,
        Err(e) => Synced::Failed(CoreError::Store(e)),
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, net::IpAddr};

    use super::*;
    use crate::{
        core::refresh::RefreshOutcome,
        driver::{
            Capabilities, DriverError, ExitKind, ExitStatus, RouterExit, RouterNetwork, RouterRule,
            RouterState, RuleOrder, RuleTarget,
            fake::{FakeDriver, FakeOp},
        },
        fetch::fake::FakeFetcher,
        model::{
            AddressEntry, AddressValue, Destination, DestinationKind, ExitId, GroupId, Members,
            NetworkId, Origin, Ports, ResolutionStatus, RuleId,
        },
        store::{Entity, Store},
    };

    pub(super) const NOW: Timestamp = 1_000_000;
    pub(super) const LATER: Timestamp = NOW + 3_600;
    const DOMAIN: &str = "a.example.com";

    pub(super) type TestService = Service<FakeDriver, FakeFetcher>;

    pub(super) fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    pub(super) fn value(text: &str) -> AddressValue {
        AddressValue::parse(text).unwrap()
    }

    fn network(id: &str, subnet: &str) -> RouterNetwork {
        RouterNetwork {
            id: NetworkId(id.into()),
            name: id.into(),
            subnet: Some(subnet.into()),
            vlan: None,
            dhcp_dns: vec![ip("192.168.1.1")],
            local: true,
        }
    }

    fn exit(id: &str, kind: ExitKind, addresses: &[&str], peer: Option<&str>) -> RouterExit {
        RouterExit {
            id: ExitId(id.into()),
            name: id.into(),
            kind,
            enabled: true,
            status: ExitStatus::Connected,
            addresses: addresses.iter().map(|a| ip(a)).collect(),
            peer: peer.map(str::to_string),
            server: None,
        }
    }

    pub(super) fn service() -> TestService {
        service_with_limit(2048)
    }

    /// LAN and guest networks, WAN 198.51.100.1, VPN server 198.51.100.7, no rules;
    /// at most `max_addresses` addresses per rule.
    fn service_with_limit(max_addresses: usize) -> TestService {
        let state = RouterState {
            networks: vec![
                network("lan", "192.168.1.0/24"),
                network("guest", "192.168.2.0/24"),
            ],
            clients: Vec::new(),
            exits: vec![
                exit("wan", ExitKind::Wan, &["198.51.100.1"], None),
                exit("vpn", ExitKind::WireGuard, &[], Some("198.51.100.7")),
            ],
            rules: Vec::new(),
        };
        let caps = Capabilities {
            kill_switch: true,
            router_domains: true,
            rule_order: RuleOrder::Undocumented,
            max_addresses,
        };
        let driver = FakeDriver::with_capabilities(state, caps);
        let service = Service::new(driver, FakeFetcher::new(), Store::open_memory());
        service.allow_test_ranges();
        service
    }

    pub(super) fn members(networks: &[&str]) -> Members {
        Members::some(networks.iter().map(|n| NetworkId((*n).into())), []).unwrap()
    }

    pub(super) fn sites(domains: &[&str]) -> Destination {
        Destination {
            id: DestinationId(0),
            name: "Сайты".into(),
            kind: DestinationKind::Domains,
            domains: domains.iter().map(|d| d.to_string()).collect(),
            list_url: None,
            ports: Ports::default(),
            resolvers: Vec::new(),
            internal: false,
            read_only: None,
            groups: Default::default(),
            exits: Vec::new(),
            enabled: true,
            kill_switch: false,
        }
    }

    pub(super) fn manual(texts: &[&str]) -> Vec<AddressEntry> {
        texts
            .iter()
            .map(|t| AddressEntry {
                value: value(t),
                origin: Origin::Manual,
                comment: String::new(),
                first_seen: 0,
                last_confirmed: 0,
                watch_domain: None,
            })
            .collect()
    }

    pub(super) fn answer(service: &TestService, ips: &[&str]) {
        answer_for(service, DOMAIN, ips);
    }

    pub(super) fn answer_for(service: &TestService, domain: &str, ips: &[&str]) {
        let ips = ips.iter().map(|i| ip(i)).collect();
        service.fetcher.set_lookup(domain, Ok((ips, 600)));
    }

    /// An applied destination resolving `DOMAIN`, with `manual` addresses of its own, and a
    /// routing draft through "vpn" from one group per network. Nothing is on the router yet.
    pub(super) async fn setup(
        service: &TestService,
        manual_entries: Vec<AddressEntry>,
        networks: &[&str],
    ) -> (DestinationId, Vec<GroupId>) {
        let networks: Vec<String> = networks.iter().map(|n| n.to_string()).collect();
        service
            .store()
            .write(move |repo| {
                let d = repo.save_destination_draft(None, sites(&[DOMAIN]), manual_entries)?;
                repo.promote(Entity::Destination(d))?;
                let mut groups = Vec::new();
                for network in &networks {
                    let g = repo.save_group_draft(None, network.clone(), members(&[network]))?;
                    repo.promote(Entity::Group(g))?;
                    groups.push(g);
                }
                let exits = vec![ExitId("vpn".into())];
                repo.save_routing(d, groups.iter().copied().collect(), exits, true, false)?;
                Ok((d, groups))
            })
            .await
            .unwrap()
    }

    /// Plans and applies everything; every item must go through.
    pub(super) async fn apply_all(service: &TestService) {
        service.plan(NOW).await.unwrap();
        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();
        for (id, result) in &report.items {
            assert_eq!(result, &ItemResult::Applied, "{id}");
        }
    }

    pub(super) async fn refresh(
        service: &TestService,
        d: DestinationId,
        now: Timestamp,
    ) -> RefreshOutcome {
        service.refresh_destination(d, now).await.unwrap()
    }

    pub(super) async fn rule_of(service: &TestService, d: DestinationId) -> RouterRule {
        let id = service
            .store()
            .read(move |repo| repo.destination_rule(d))
            .await
            .unwrap()
            .expect("destination has a rule");
        service
            .driver()
            .state()
            .rules
            .into_iter()
            .find(|r| r.id.as_ref() == Some(&id))
            .expect("rule is on the router")
    }

    /// One look of the router watch at `now`; each look must use a later
    /// `now`, so the router is read again.
    pub(super) async fn look(service: &TestService, now: Timestamp) {
        let state = service.observe(now).await.expect("router read");
        service.note_drift(now, &state).await;
    }

    pub(super) async fn model(service: &TestService) -> EffectiveModel {
        service.store().read(EffectiveModel::load).await.unwrap()
    }

    pub(super) async fn applied(service: &TestService, d: DestinationId) -> Destination {
        let model = model(service).await;
        model.destinations[&d].stored.applied.clone().unwrap()
    }

    pub(super) async fn kinds(service: &TestService) -> Vec<String> {
        let mut events = service.events(None, 100).await.unwrap();
        events.reverse();
        events.into_iter().map(|e| e.kind).collect()
    }

    /// A tracked destination with its LAN rule written, and the router's list
    /// edited by hand after a first look.
    pub(super) async fn hand_edited(service: &TestService) -> DestinationId {
        let (d, _, _) = applied_once(service).await;
        look(service, NOW).await;
        let rule = rule_id(service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.1"), value("203.0.113.9")],
                ports: Ports::default(),
            };
        });
        d
    }

    /// The rule revision the hand edit of `d` is shown in.
    pub(super) async fn shown(service: &TestService, d: DestinationId) -> String {
        hand_edits(&model(service).await, &service.driver().state())
            .remove(&d)
            .expect("a hand edit")
            .revision()
            .to_string()
    }

    pub(super) async fn rule_id(service: &TestService, d: DestinationId) -> RuleId {
        rule_of(service, d).await.id.unwrap()
    }

    pub(super) fn targets(rule: &RouterRule) -> BTreeSet<AddressValue> {
        match &rule.target {
            RuleTarget::Addresses { values, .. } => values.iter().cloned().collect(),
            other => panic!("not an address rule: {other:?}"),
        }
    }

    pub(super) fn set(texts: &[&str]) -> BTreeSet<AddressValue> {
        texts.iter().map(|t| value(t)).collect()
    }

    pub(super) async fn synced(service: &TestService, d: DestinationId) -> Option<ResolutionId> {
        service
            .store()
            .read(move |repo| repo.destination_synced(d))
            .await
            .unwrap()
    }

    async fn status(service: &TestService, r: ResolutionId) -> ResolutionStatus {
        service
            .store()
            .read(move |repo| repo.resolution(r))
            .await
            .unwrap()
            .unwrap()
            .status
    }

    /// A destination applied with 192.0.2.1 for one group on the LAN.
    pub(super) async fn applied_once(
        service: &TestService,
    ) -> (DestinationId, GroupId, ResolutionId) {
        let (d, groups) = setup(service, Vec::new(), &["lan"]).await;
        answer(service, &["192.0.2.1"]);
        let RefreshOutcome::NewCurrent(first, _) = refresh(service, d, NOW).await else {
            panic!("first refresh must give a current version");
        };
        apply_all(service).await;
        assert_eq!(targets(&rule_of(service, d).await), set(&["192.0.2.1"]));
        assert_eq!(synced(service, d).await, Some(first));
        (d, groups[0], first)
    }

    #[tokio::test]
    async fn ip_change_updates_rule_automatically() {
        let service = service();
        let (d, _, _) = applied_once(&service).await;
        answer(&service, &["192.0.2.2"]);

        let RefreshOutcome::NewCurrent(second, _) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a new current version");
        };

        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.2"]));
        assert_eq!(synced(&service, d).await, Some(second));
        assert!(service.plan(LATER).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn sync_skips_rule_changed_on_router() {
        let service = service();
        let (d, _, _) = applied_once(&service).await;
        let edited_id = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&edited_id, |rule| rule.kill_switch = true);
        answer(&service, &["192.0.2.2"]);

        let RefreshOutcome::NewCurrent(_, report) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a new current version");
        };

        assert_eq!(
            report.unwrap().items,
            vec![(d, ItemResult::Skipped(vec![Reason::ChangedOnRouter]))]
        );
        let edited_rule = rule_of(&service, d).await;
        assert_eq!(targets(&edited_rule), set(&["192.0.2.1"]));
        assert!(edited_rule.kill_switch);
    }

    /// Both groups' networks are the rule's sources; a sync keeps them.
    #[tokio::test]
    async fn sync_keeps_the_sources_of_every_group() {
        let service = service();
        let (d, _) = setup(&service, Vec::new(), &["lan", "guest"]).await;
        answer(&service, &["192.0.2.1"]);
        refresh(&service, d, NOW).await;
        apply_all(&service).await;
        answer(&service, &["192.0.2.2"]);

        refresh(&service, d, LATER).await;

        let rule = rule_of(&service, d).await;
        assert_eq!(targets(&rule), set(&["192.0.2.2"]));
        assert_eq!(rule.sources, members(&["lan", "guest"]));
    }

    #[tokio::test]
    async fn draft_blocks_sync_and_apply_uses_latest() {
        let service = service();
        let (d, g, _) = applied_once(&service).await;
        service
            .edit(move |repo| {
                repo.save_group_draft(Some(g), "lan".into(), members(&["lan", "guest"]))?;
                Ok(())
            })
            .await
            .unwrap();
        answer(&service, &["192.0.2.2"]);

        let RefreshOutcome::NewCurrent(second, _) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a new current version");
        };
        let report = service.sync_destination(d, LATER).await.unwrap();

        assert_eq!(
            report.items,
            vec![(d, ItemResult::Skipped(vec![Reason::Draft]))]
        );
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));

        apply_all(&service).await;

        let rule = rule_of(&service, d).await;
        assert_eq!(targets(&rule), set(&["192.0.2.2"]));
        assert_eq!(rule.sources, members(&["lan", "guest"]));
        assert_eq!(synced(&service, d).await, Some(second));

        answer(&service, &["192.0.2.3"]);
        refresh(&service, d, LATER + 3_600).await;
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.3"]));
    }

    #[tokio::test]
    async fn held_version_is_not_written_until_accepted() {
        let service = service();
        let (d, _, first) = applied_once(&service).await;
        let grown = ["192.0.2.10", "192.0.2.20", "192.0.2.30", "192.0.2.40"];
        answer(&service, &grown);

        let RefreshOutcome::Held(held, _) = refresh(&service, d, LATER).await else {
            panic!("a fourfold set must wait for confirmation");
        };
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
        assert_eq!(synced(&service, d).await, Some(first));

        let report = service.accept_resolution(held, LATER).await.unwrap();

        assert_eq!(report.items, vec![(d, ItemResult::Applied)]);
        assert_eq!(targets(&rule_of(&service, d).await), set(&grown));
        assert_eq!(status(&service, held).await, ResolutionStatus::Current);
        assert_eq!(status(&service, first).await, ResolutionStatus::Previous);
        assert_eq!(synced(&service, d).await, Some(held));
    }

    #[tokio::test]
    async fn rollback_to_previous_rewrites_rule() {
        let service = service();
        let (d, _, first) = applied_once(&service).await;
        answer(&service, &["192.0.2.2"]);
        let RefreshOutcome::NewCurrent(second, _) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a new current version");
        };
        assert_eq!(status(&service, first).await, ResolutionStatus::Previous);

        let report = service.accept_resolution(first, LATER).await.unwrap();

        assert_eq!(report.items, vec![(d, ItemResult::Applied)]);
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
        assert_eq!(status(&service, first).await, ResolutionStatus::Current);
        assert_eq!(status(&service, second).await, ResolutionStatus::Previous);
        assert_eq!(synced(&service, d).await, Some(first));
    }

    #[tokio::test]
    async fn accept_rejects_version_of_other_config() {
        let service = service();
        let (d, _, first) = applied_once(&service).await;
        service
            .edit(move |repo| {
                let mut draft = sites(&["b.example.com"]);
                draft.id = d;
                repo.save_destination_draft(Some(d), draft, Vec::new())?;
                Ok(())
            })
            .await
            .unwrap();

        let result = service.accept_resolution(first, LATER).await;

        assert!(
            matches!(&result, Err(e) if e.to_string() == "the version belongs to another configuration"),
            "{result:?}"
        );
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
    }

    #[tokio::test]
    async fn manual_and_resolved_addresses_are_merged() {
        let service = service();
        let (d, _) = setup(&service, manual(&["192.0.2.4", "203.0.113.9"]), &["lan"]).await;
        answer(&service, &["192.0.2.5", "203.0.113.9"]);
        refresh(&service, d, NOW).await;

        apply_all(&service).await;

        let rule = rule_of(&service, d).await;
        assert_eq!(targets(&rule), set(&["192.0.2.4/31", "203.0.113.9"]));
    }

    #[tokio::test]
    async fn rule_changed_during_sync_is_conflict() {
        let service = service();
        let (d, _, first) = applied_once(&service).await;
        answer(&service, &["192.0.2.2"]);
        let RefreshOutcome::NewCurrent(second, _) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a new current version");
        };
        let id = rule_id(&service, d).await;
        service
            .driver()
            .external_edit_after_next_read(&id, |rule| rule.enabled = false);

        let report = service.accept_resolution(first, LATER).await.unwrap();

        assert_eq!(report.items, vec![(d, ItemResult::Conflict)]);
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.2"]));
        assert_eq!(synced(&service, d).await, Some(second));
    }

    #[tokio::test]
    async fn destination_without_synced_version_waits_for_queue() {
        let service = service();
        let (d, _, _) = applied_once(&service).await;
        service
            .store()
            .write(move |repo| repo.set_destination_synced(d, None))
            .await
            .unwrap();
        answer(&service, &["192.0.2.2"]);

        let RefreshOutcome::NewCurrent(_, report) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a new current version");
        };

        let queue = ItemResult::Skipped(vec![Reason::NeedsQueue]);
        assert_eq!(report.unwrap().items, vec![(d, queue)]);
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
    }

    #[tokio::test]
    async fn accept_over_limit_version_is_not_written() {
        let service = service_with_limit(2);
        let (d, _, first) = applied_once(&service).await;
        answer(&service, &["192.0.2.10", "192.0.2.20", "192.0.2.30"]);
        let RefreshOutcome::Held(held, _) = refresh(&service, d, LATER).await else {
            panic!("a set over the router limit must wait for confirmation");
        };

        let report = service.accept_resolution(held, LATER).await.unwrap();

        let too_many = ItemResult::Skipped(vec![Reason::TooManyAddresses { count: 3, max: 2 }]);
        assert_eq!(report.items, vec![(d, too_many)]);
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
        assert_eq!(synced(&service, d).await, Some(first));
    }

    #[tokio::test]
    async fn refresh_keeps_new_version_when_sync_fails() {
        let service = service();
        let (d, _, first) = applied_once(&service).await;
        answer(&service, &["192.0.2.2"]);
        // The refresh reads the router from the cache; only the sync reads it fresh.
        service.state(LATER).await.unwrap();
        let down = DriverError::Unavailable("нет связи".into());
        service.driver().fail_next(FakeOp::Read, down);

        let outcome = service.refresh_destination(d, LATER).await.unwrap();

        let RefreshOutcome::NewCurrent(second, Err(reason)) = outcome else {
            panic!("the version must be stored and the sync error reported: {outcome:?}");
        };
        assert!(reason.contains("нет связи"), "{reason}");
        assert_eq!(status(&service, second).await, ResolutionStatus::Current);
        assert_eq!(synced(&service, d).await, Some(first));

        let report = service.sync_destination(d, LATER).await.unwrap();
        assert_eq!(report.items, vec![(d, ItemResult::Applied)]);
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.2"]));
    }

    /// After a partial apply of a config change and a group edit, the
    /// destination written with the new config's version no longer matches the
    /// applied group: discarding the drafts would leave the router ahead (R19).
    #[tokio::test]
    async fn discard_refused_after_partial_apply_of_config_change() {
        let service = service();
        let (d, g, _) = applied_once(&service).await;
        let other = service
            .edit(move |repo| {
                let mut other = sites(&[]);
                other.name = "Другие".into();
                other.kind = DestinationKind::Addresses;
                other.groups = BTreeSet::from([g]);
                other.exits = vec![ExitId("vpn".into())];
                repo.save_destination_draft(None, other, manual(&["198.51.100.9"]))
            })
            .await
            .unwrap();
        apply_all(&service).await;
        service
            .edit(move |repo| {
                let mut draft = repo.destinations()?[0].applied.clone().unwrap();
                draft.domains = vec!["b.example.com".into()];
                repo.save_destination_draft(Some(d), draft, Vec::new())?;
                repo.save_group_draft(Some(g), "lan".into(), members(&["lan", "guest"]))?;
                Ok(())
            })
            .await
            .unwrap();
        answer_for(&service, "b.example.com", &["192.0.2.2"]);
        refresh(&service, d, LATER).await;
        service.plan(LATER).await.unwrap();
        let other_rule = rule_id(&service, other).await;
        service
            .driver()
            .external_edit_after_next_read(&other_rule, |rule| rule.enabled = false);
        let report = service.apply(&BTreeSet::new(), LATER).await.unwrap();
        assert_eq!(
            report.result(&format!("destination:{}", d.0)),
            Some(&ItemResult::Applied)
        );
        assert_eq!(
            report.result(&format!("destination:{}", other.0)),
            Some(&ItemResult::Conflict)
        );

        let result = service.discard(NOW).await;

        assert!(
            matches!(&result, Err(CoreError::Diverged(ids)) if ids == &vec![d]),
            "{result:?}"
        );
    }

    /// Discarding a draft compares the router with the version the destination was
    /// last written with, not with a newer one the draft kept from the router (R19).
    #[tokio::test]
    async fn discard_after_ip_change_under_draft() {
        let service = service();
        let (d, g, _) = applied_once(&service).await;
        service
            .edit(move |repo| {
                repo.save_group_draft(Some(g), "lan".into(), members(&["lan", "guest"]))?;
                Ok(())
            })
            .await
            .unwrap();
        answer(&service, &["192.0.2.2"]);
        refresh(&service, d, LATER).await;

        service.discard(NOW).await.unwrap();

        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
    }

    /// A new Current version whose sync failed is synced on the next tick, which
    /// has nothing due to refresh (P-R9).
    #[tokio::test]
    async fn refresh_due_retries_pending_sync() {
        let service = service();
        let (d, _, first) = applied_once(&service).await;
        answer(&service, &["192.0.2.2"]);
        let down = DriverError::Unavailable("нет связи".into());
        service.driver().fail_next(FakeOp::Update, down);
        let RefreshOutcome::NewCurrent(second, _) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a current version");
        };
        assert_eq!(synced(&service, d).await, Some(first));

        let run = service.refresh_due(LATER + 1).await.unwrap();

        assert!(run.refreshed.is_empty());
        assert_eq!(run.synced.len(), 1);
        assert_eq!(run.synced[0].0, d);
        assert_eq!(synced(&service, d).await, Some(second));
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.2"]));
        let again = service.refresh_due(LATER + 2).await.unwrap();
        assert!(again.synced.is_empty(), "nothing is left to retry");
    }

    /// A lagging destination that is also due and refreshes to the same
    /// addresses still gets its sync retried in the same run.
    #[tokio::test]
    async fn unchanged_refresh_does_not_defer_pending_sync() {
        let service = service();
        let (d, _, _) = applied_once(&service).await;
        answer(&service, &["192.0.2.2"]);
        let down = DriverError::Unavailable("нет связи".into());
        service.driver().fail_next(FakeOp::Update, down);
        let RefreshOutcome::NewCurrent(second, _) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a current version");
        };

        let run = service.refresh_now(LATER + 1).await.unwrap();

        assert_eq!(run.refreshed, vec![(d, RefreshOutcome::Unchanged)]);
        assert_eq!(run.synced.len(), 1);
        assert_eq!(synced(&service, d).await, Some(second));
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.2"]));
    }

    /// Another destination's new version in the same run does not stand in
    /// for the lagging one's retry.
    #[tokio::test]
    async fn another_destinations_new_version_does_not_defer_a_pending_sync() {
        let service = service();
        let (d, group, _) = applied_once(&service).await;
        let other = service
            .store()
            .write(move |repo| {
                let other =
                    repo.save_destination_draft(None, sites(&["two.example"]), Vec::new())?;
                repo.promote(Entity::Destination(other))?;
                let exits = vec![ExitId("vpn".into())];
                repo.save_routing(other, BTreeSet::from([group]), exits, true, false)?;
                Ok(other)
            })
            .await
            .unwrap();
        answer_for(&service, "two.example", &["192.0.2.50"]);
        refresh(&service, other, NOW).await;
        apply_all(&service).await;
        answer(&service, &["192.0.2.2"]);
        let down = DriverError::Unavailable("нет связи".into());
        service.driver().fail_next(FakeOp::Update, down);
        let RefreshOutcome::NewCurrent(second, _) = refresh(&service, d, LATER).await else {
            panic!("a new address must give a current version");
        };
        answer_for(&service, "two.example", &["192.0.2.51"]);

        let run = service.refresh_now(LATER + 1).await.unwrap();

        assert!(matches!(
            run.refreshed.iter().find(|(id, _)| *id == other),
            Some((_, RefreshOutcome::NewCurrent(..)))
        ));
        assert_eq!(synced(&service, d).await, Some(second));
        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.2"]));
    }
}
