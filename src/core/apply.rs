//! Executes an apply plan through the driver, one rule write at a time.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    CoreError, Revisions,
    plan::{EffectiveModel, PlanItem, PlanKind, applied_or_draft},
    reason::Reason,
    settings::draft as settings_draft,
};
use crate::{
    driver::{DriverError, RouterDriver, RouterState},
    model::{DestinationId, ExitId, ResolutionId, RuleId},
    store::{Entity, Store},
};

pub(super) const NOT_SAVED: &str = "the router was changed, but UniFork did not save it";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemResult {
    Applied,
    /// Never empty.
    Skipped(Vec<Reason>),
    /// The rule changed on the router after the plan was built; the draft stays.
    Conflict,
    Failed(String),
}

/// Per plan item, in plan order: the item id and what happened to it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplyReport {
    pub items: Vec<(String, ItemResult)>,
}

impl ApplyReport {
    pub fn result(&self, id: &str) -> Option<&ItemResult> {
        self.items.iter().find(|(key, _)| key == id).map(|(_, r)| r)
    }
}

/// Runs the destination items in plan order, then promotes each group whose
/// destinations all went through. Never retries a write. `state` is the
/// router read the plan was built from.
pub(super) async fn execute<D: RouterDriver>(
    driver: &D,
    store: &Store,
    model: &EffectiveModel,
    state: &RouterState,
    plan: Vec<PlanItem>,
    confirmed: &BTreeSet<String>,
    shown: Option<&Revisions>,
) -> Result<ApplyReport, CoreError> {
    let mut results: BTreeMap<String, ItemResult> = BTreeMap::new();
    let mut through: BTreeMap<DestinationId, bool> = BTreeMap::new();

    for item in &plan {
        let destination = match &item.kind {
            PlanKind::LocalOnly(Entity::Group(_)) | PlanKind::LocalSettings => continue,
            PlanKind::LocalOnly(Entity::Destination(id))
            | PlanKind::CreateRule(id, _)
            | PlanKind::LinkRule(id, _)
            | PlanKind::UpdateRule(id, ..)
            | PlanKind::DeleteRule(id, ..) => *id,
        };
        let entry = model.destinations.get(&destination);
        let linked = entry.and_then(|e| e.rule_id.as_ref());
        let version = entry.and_then(|e| Some(e.resolved.as_ref()?.id));
        let result = match runnable(item, confirmed) {
            Err(reason) => ItemResult::Skipped(reason),
            Ok(()) if changed_since_shown(&item.kind, linked, shown) => ItemResult::Conflict,
            Ok(()) => run_item(driver, store, &item.kind, version, state).await,
        };
        through.insert(destination, result == ItemResult::Applied);
        results.insert(item.id.clone(), result);
    }

    // R14: a group is promoted only once every destination that uses it,
    // before or after the drafts, went through or needed no write.
    let mut promote = Vec::new();
    for &id in model.groups.keys() {
        let entity = Entity::Group(id);
        let all_through = model
            .destinations
            .iter()
            .filter(|(_, entry)| applied_or_draft(&entry.stored, |d| d.groups.contains(&id)))
            .all(|(d, _)| through.get(d).copied().unwrap_or(true));
        let own = plan
            .iter()
            .find(|item| item.kind == PlanKind::LocalOnly(entity));
        let blocked = own.map(|item| item.blocked.clone()).unwrap_or_default();
        let result = if !blocked.is_empty() {
            ItemResult::Skipped(blocked)
        } else if all_through {
            // Promoting a group without a draft is a no-op.
            promote.push(entity);
            ItemResult::Applied
        } else {
            ItemResult::Skipped(vec![Reason::WaitsForDestinations])
        };
        if let Some(item) = own {
            results.insert(item.id.clone(), result);
        }
    }
    store
        .write(move |repo| promote.into_iter().try_for_each(|e| repo.promote(e)))
        .await?;

    if plan.iter().any(|item| item.kind == PlanKind::LocalSettings) {
        store.write(settings_draft::apply).await?;
        results.insert(settings_draft::ITEM_ID.into(), ItemResult::Applied);
    }

    let items = plan
        .into_iter()
        .map(|item| {
            let result = results
                .remove(&item.id)
                .unwrap_or_else(|| ItemResult::Skipped(vec![Reason::WaitsForDestinations]));
            (item.id, result)
        })
        .collect();
    Ok(ApplyReport { items })
}

/// The destination's `linked` rule is not on the router as the user was
/// shown it: another revision, deleted since, or nothing shown at all. A rule
/// already missing when shown may be created again.
fn changed_since_shown(
    kind: &PlanKind,
    linked: Option<&RuleId>,
    shown: Option<&Revisions>,
) -> bool {
    let fresh = match kind {
        PlanKind::UpdateRule(.., revision) | PlanKind::DeleteRule(.., revision) => Some(revision),
        PlanKind::CreateRule(..) | PlanKind::LinkRule(..) => None,
        PlanKind::LocalOnly(_) | PlanKind::LocalSettings => return false,
    };
    let Some(linked) = linked else {
        return false;
    };
    shown.is_none_or(|shown| shown.get(linked) != fresh)
}

/// `Err(reasons)` unless the item is free to run or the user confirmed it.
fn runnable(item: &PlanItem, confirmed: &BTreeSet<String>) -> Result<(), Vec<Reason>> {
    if item.blocked.is_empty() || (item.needs_confirmation && confirmed.contains(&item.id)) {
        Ok(())
    } else {
        Err(item.blocked.clone())
    }
}

/// One router write (none for a link or a local item) followed by the store
/// write that records it: the address `version` and the exit the rule now
/// carries, then the destination's draft promoted.
async fn run_item<D: RouterDriver>(
    driver: &D,
    store: &Store,
    kind: &PlanKind,
    version: Option<ResolutionId>,
    state: &RouterState,
) -> ItemResult {
    let (destination, link) = match kind {
        PlanKind::LocalOnly(Entity::Destination(id)) => (*id, Link::Keep(rule_ids(state))),
        PlanKind::CreateRule(id, rule) => match driver.create_rule(rule).await {
            Ok(rule_id) => (*id, Link::Set(rule_id, rule.exit.clone())),
            Err(e) => return driver_failure(e),
        },
        PlanKind::LinkRule(id, rule_id) => {
            let live = state.rules.iter().find(|r| r.id.as_ref() == Some(rule_id));
            let Some(exit) = live.map(|r| r.exit.clone()) else {
                return ItemResult::Conflict;
            };
            (*id, Link::Set(rule_id.clone(), exit))
        }
        PlanKind::UpdateRule(id, rule_id, rule, revision) => {
            match driver.update_rule(rule_id, rule, revision).await {
                Ok(()) => (*id, Link::Written(rule.exit.clone())),
                Err(e) => return driver_failure(e),
            }
        }
        PlanKind::DeleteRule(id, rule_id, revision) => {
            match driver.delete_rule(rule_id, revision).await {
                Ok(()) => (*id, Link::Unset(rule_id.clone())),
                Err(e) => return driver_failure(e),
            }
        }
        PlanKind::LocalOnly(Entity::Group(_)) | PlanKind::LocalSettings => {
            unreachable!("local items run after destinations")
        }
    };
    let saved = store
        .write(move |repo| {
            match &link {
                Link::Set(rule_id, exit) => {
                    repo.set_destination_rule(destination, Some(rule_id))?;
                    repo.set_destination_synced(destination, version)?;
                    repo.set_active_exit(destination, Some(exit))?;
                }
                Link::Written(exit) => {
                    repo.set_destination_synced(destination, version)?;
                    repo.set_active_exit(destination, Some(exit))?;
                }
                // Read before promoting: promoting a delete removes the row.
                Link::Unset(rule_id)
                    if repo.destination_rule(destination)?.as_ref() == Some(rule_id) =>
                {
                    repo.set_destination_rule(destination, None)?;
                    repo.set_active_exit(destination, None)?;
                }
                Link::Keep(live) => match repo.destination_rule(destination)? {
                    // A local-only item with a rule gone from the router: the link is
                    // stale and a later create must not read as «создать заново».
                    Some(rule_id) if !live.contains(&rule_id) => {
                        repo.set_destination_rule(destination, None)?;
                        repo.set_active_exit(destination, None)?;
                    }
                    // The live rule already is the planned one: it holds this
                    // version, and a later sync of the config goes from it.
                    Some(_) if version.is_some() => {
                        repo.set_destination_synced(destination, version)?;
                    }
                    _ => {}
                },
                Link::Unset(_) => {}
            }
            repo.promote(Entity::Destination(destination))
        })
        .await;
    match saved {
        Ok(()) => ItemResult::Applied,
        Err(e) => ItemResult::Failed(format!("{NOT_SAVED}: {e}")),
    }
}

/// What the destination's stored rule link becomes after its item.
enum Link {
    /// No router write; the ids of the rules the router has, to drop a stale link.
    Keep(BTreeSet<RuleId>),
    /// The rule is now the planned one, on this exit: created or linked.
    Set(RuleId, ExitId),
    /// The linked rule is now the planned one, on this exit.
    Written(ExitId),
    /// The rule was deleted; the destination must no longer point at it.
    Unset(RuleId),
}

fn rule_ids(state: &RouterState) -> BTreeSet<RuleId> {
    state.rules.iter().filter_map(|r| r.id.clone()).collect()
}

pub(super) fn driver_failure(e: DriverError) -> ItemResult {
    match e {
        DriverError::Conflict => ItemResult::Conflict,
        other => ItemResult::Failed(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::{Service, plan::build_plan},
        driver::{
            DriverError, ExitKind, ExitStatus, RouterExit, RouterNetwork, RouterRule, RouterState,
            RuleTarget,
            fake::{FakeDriver, FakeOp},
        },
        fetch::fake::FakeFetcher,
        model::{
            AddressEntry, AddressValue, Destination, DestinationId, DestinationKind, ExitId,
            GroupId, Members, NetworkId, Origin, Ports, RuleId, Timestamp,
        },
        store::{Draft, Entity, Repo, StoreError},
    };

    const EXIT: &str = "wg1";
    const NOW: Timestamp = 1_800_000_000;

    fn members(networks: &[&str]) -> Members {
        Members::some(networks.iter().map(|n| NetworkId((*n).into())), []).unwrap()
    }

    fn values(texts: &[&str]) -> Vec<AddressValue> {
        texts
            .iter()
            .map(|t| AddressValue::parse(t).unwrap())
            .collect()
    }

    fn entries(texts: &[&str]) -> Vec<AddressEntry> {
        values(texts)
            .into_iter()
            .map(|value| AddressEntry {
                value,
                origin: Origin::Manual,
                comment: String::new(),
                first_seen: 0,
                last_confirmed: 0,
                watch_domain: None,
            })
            .collect()
    }

    /// A destination without routing.
    fn destination(name: &str) -> Destination {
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
            groups: Default::default(),
            exits: Vec::new(),
            enabled: true,
            kill_switch: false,
        }
    }

    /// A destination routed from `group` through `EXIT`.
    fn routed(name: &str, group: GroupId) -> Destination {
        Destination {
            groups: BTreeSet::from([group]),
            exits: vec![ExitId(EXIT.into())],
            ..destination(name)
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

    fn router_rule(id: &str, name: &str, address: &str) -> RouterRule {
        RouterRule {
            id: Some(RuleId(id.into())),
            name: name.into(),
            enabled: true,
            kill_switch: false,
            sources: members(&["lan"]),
            target: RuleTarget::Addresses {
                values: values(&[address]),
                ports: Ports::default(),
            },
            exit: ExitId(EXIT.into()),
            revision: String::new(),
        }
    }

    fn router(rules: Vec<RouterRule>) -> FakeDriver {
        FakeDriver::new(RouterState {
            networks: vec![network("lan"), network("guest")],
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
            rules,
        })
    }

    fn applied_destination(
        repo: &Repo,
        group: GroupId,
        name: &str,
        address: &str,
        rule: &str,
    ) -> Result<DestinationId, StoreError> {
        let d = repo.save_destination_draft(None, routed(name, group), entries(&[address]))?;
        repo.promote(Entity::Destination(d))?;
        repo.set_destination_rule(d, Some(&RuleId(rule.into())))?;
        Ok(d)
    }

    /// Group "Дом" (lan) used by a.example.com (rule r1) and b.example.com
    /// (rule r2), both in sync with the router.
    async fn two_destinations() -> (
        Service<FakeDriver, FakeFetcher>,
        GroupId,
        DestinationId,
        DestinationId,
    ) {
        let service = Service::new(
            router(vec![
                router_rule("r1", "a.example.com", "192.0.2.1"),
                router_rule("r2", "b.example.com", "192.0.2.2"),
            ]),
            FakeFetcher::new(),
            Store::open_memory(),
        );
        let (g, first, second) = service
            .store()
            .write(|repo| {
                let g = repo.save_group_draft(None, "Дом".into(), members(&["lan"]))?;
                repo.promote(Entity::Group(g))?;
                let first = applied_destination(repo, g, "a.example.com", "192.0.2.1", "r1")?;
                let second = applied_destination(repo, g, "b.example.com", "192.0.2.2", "r2")?;
                Ok((g, first, second))
            })
            .await
            .unwrap();
        let model = service.store().read(EffectiveModel::load).await.unwrap();
        let caps = service.driver().capabilities();
        assert!(build_plan(&model, &service.driver().state(), &caps).is_empty());
        (service, g, first, second)
    }

    async fn edit_group(service: &Service<FakeDriver, FakeFetcher>, g: GroupId) {
        service
            .store()
            .write(move |repo| {
                repo.save_group_draft(Some(g), "Дом".into(), members(&["lan", "guest"]))?;
                Ok(())
            })
            .await
            .unwrap();
    }

    fn rule(service: &Service<FakeDriver, FakeFetcher>, id: &str) -> Option<RouterRule> {
        let id = RuleId(id.into());
        service
            .driver()
            .state()
            .rules
            .into_iter()
            .find(|r| r.id.as_ref() == Some(&id))
    }

    fn key(d: DestinationId) -> String {
        format!("destination:{}", d.0)
    }

    /// After a full apply: nothing left to plan and no draft anywhere.
    async fn assert_settled(service: &Service<FakeDriver, FakeFetcher>) {
        assert_eq!(service.plan(NOW).await.unwrap(), Vec::new());
        let (groups, destinations, addresses) = service
            .store()
            .read(|repo| {
                let destinations = repo.destinations()?;
                let mut addresses = Vec::new();
                for d in destinations.iter().filter_map(|d| d.applied.as_ref()) {
                    addresses.push((repo.addresses(d.id)?, repo.applied_addresses(d.id)?));
                }
                Ok((repo.groups()?, destinations, addresses))
            })
            .await
            .unwrap();
        assert!(groups.iter().all(|s| s.draft.is_none()), "group draft left");
        assert!(
            destinations.iter().all(|s| s.draft.is_none()),
            "destination draft left"
        );
        assert!(
            addresses
                .iter()
                .all(|(effective, applied)| effective == applied),
            "draft address list left"
        );
    }

    async fn group_draft(service: &Service<FakeDriver, FakeFetcher>, g: GroupId) -> bool {
        let groups = service.store().read(|repo| repo.groups()).await.unwrap();
        groups
            .iter()
            .find(|s| s.effective().is_some_and(|v| v.id == g))
            .expect("group exists")
            .draft
            .is_some()
    }

    #[tokio::test]
    async fn apply_writes_one_event_per_item() {
        let (service, g, first, second) = two_destinations().await;
        edit_group(&service, g).await;
        service.plan(NOW).await.unwrap();
        service
            .driver()
            .fail_next(FakeOp::Update, DriverError::Unavailable("down".into()));

        service.apply(&BTreeSet::new(), NOW).await.unwrap();

        let events = service.events(None, 10).await.unwrap();
        let seen: Vec<_> = events
            .iter()
            .rev()
            .map(|e| (e.object.clone(), e.level.as_str(), e.kind.as_str(), e.at))
            .collect();
        assert_eq!(
            seen,
            vec![
                (key(first), "error", "apply", NOW),
                (key(second), "info", "apply", NOW)
            ]
        );
        assert_eq!(events[1].params["name"], "a.example.com");
    }

    #[tokio::test]
    async fn apply_group_edit_updates_all_destinations_and_promotes() {
        let (service, g, first, second) = two_destinations().await;
        edit_group(&service, g).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(
            report.items,
            vec![
                (key(first), ItemResult::Applied),
                (key(second), ItemResult::Applied)
            ]
        );
        for id in ["r1", "r2"] {
            assert_eq!(
                rule(&service, id).unwrap().sources,
                members(&["lan", "guest"])
            );
        }
        assert!(!group_draft(&service, g).await);
        let groups = service.store().read(|repo| repo.groups()).await.unwrap();
        assert_eq!(
            groups[0].applied.as_ref().unwrap().members,
            members(&["lan", "guest"])
        );
        // The cache was dropped: the same `now` sees the router as written.
        assert_settled(&service).await;
    }

    #[tokio::test]
    async fn destination_address_edit_updates_rule_and_promotes() {
        let (service, _, first, _) = two_destinations().await;
        service
            .edit(|repo| {
                let d = repo.destinations()?[0].applied.clone().unwrap();
                repo.save_destination_draft(Some(d.id), d, entries(&["192.0.2.1", "192.0.2.10"]))?;
                Ok(())
            })
            .await
            .unwrap();

        assert_eq!(service.plan(NOW).await.unwrap().len(), 1);
        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Applied)]);
        assert_eq!(
            rule(&service, "r1").unwrap().target,
            RuleTarget::Addresses {
                values: values(&["192.0.2.1", "192.0.2.10"]),
                ports: Ports::default(),
            }
        );
        assert_settled(&service).await;
    }

    #[tokio::test]
    async fn edit_waits_for_a_running_apply() {
        let (service, g, first, second) = two_destinations().await;
        edit_group(&service, g).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);

        // `join!` polls the apply first, so it holds the lock when the edit starts.
        let none = BTreeSet::new();
        let (report, edited) = tokio::join!(
            service.apply(&none, NOW),
            service.edit(move |repo| set_kill_switch(repo, second))
        );

        assert_eq!(
            report.unwrap().items,
            vec![
                (key(first), ItemResult::Applied),
                (key(second), ItemResult::Applied)
            ]
        );
        edited.unwrap();
        assert!(!rule(&service, "r2").unwrap().kill_switch);
        let destinations = service
            .store()
            .read(|repo| repo.destinations())
            .await
            .unwrap();
        assert!(!destinations[1].applied.as_ref().unwrap().kill_switch);
        assert!(matches!(&destinations[1].draft, Some(Draft::Upsert(d)) if d.kill_switch));
        let plan = service.plan(NOW).await.unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].id, key(second));
    }

    /// Review Focus 1: a group used by two destinations stays a draft until
    /// both rules went through; the next apply writes the rest.
    #[tokio::test]
    async fn group_waits_for_all_its_destinations() {
        let (service, g, first, second) = two_destinations().await;
        edit_group(&service, g).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);
        service
            .driver()
            .fail_next(FakeOp::Update, DriverError::Unavailable("timeout".into()));

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert!(matches!(
            report.result(&key(first)),
            Some(ItemResult::Failed(_))
        ));
        assert_eq!(report.result(&key(second)), Some(&ItemResult::Applied));
        assert_eq!(rule(&service, "r1").unwrap().sources, members(&["lan"]));
        assert_eq!(
            rule(&service, "r2").unwrap().sources,
            members(&["lan", "guest"])
        );
        assert!(group_draft(&service, g).await);
        // Only the failed destination is left to apply.
        let plan = service.plan(NOW).await.unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].id, key(first));

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Applied)]);
        assert_eq!(
            rule(&service, "r1").unwrap().sources,
            members(&["lan", "guest"])
        );
        assert!(!group_draft(&service, g).await);
        assert_settled(&service).await;
    }

    /// Turns the kill switch on in the destination's routing draft.
    fn set_kill_switch(repo: &Repo, d: DestinationId) -> Result<(), StoreError> {
        let applied = repo
            .destinations()?
            .into_iter()
            .find_map(|s| s.applied.filter(|v| v.id == d))
            .unwrap();
        repo.save_routing(d, applied.groups, applied.exits, true, true)
    }

    async fn edit_kill_switch(service: &Service<FakeDriver, FakeFetcher>, d: DestinationId) {
        service
            .edit(move |repo| set_kill_switch(repo, d))
            .await
            .unwrap();
    }

    /// Review Focus 2: r1 is changed in UniFi between opening the queue and
    /// applying it.
    #[tokio::test]
    async fn conflict_is_reported_and_draft_kept() {
        let (service, _, first, second) = two_destinations().await;
        edit_kill_switch(&service, first).await;
        edit_kill_switch(&service, second).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.enabled = false);

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(
            report.items,
            vec![
                (key(first), ItemResult::Conflict),
                (key(second), ItemResult::Applied)
            ]
        );
        let r1 = rule(&service, "r1").unwrap();
        assert!(!r1.enabled, "the third-party edit stays");
        assert!(!r1.kill_switch);
        assert_eq!(r1.revision, "r1@1", "r1 was not written");
        assert!(rule(&service, "r2").unwrap().kill_switch);
        let destinations = service
            .store()
            .read(|repo| repo.destinations())
            .await
            .unwrap();
        assert!(matches!(&destinations[0].draft, Some(Draft::Upsert(d)) if d.kill_switch));
        assert!(destinations[1].draft.is_none());
        assert!(destinations[1].applied.as_ref().unwrap().kill_switch);
    }

    /// R17: nothing was shown, so no write to a linked rule is safe.
    #[tokio::test]
    async fn apply_without_a_shown_plan_is_a_conflict() {
        let (service, _, first, _) = two_destinations().await;
        edit_kill_switch(&service, first).await;
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.enabled = false);

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Conflict)]);
        let r1 = rule(&service, "r1").unwrap();
        assert!(!r1.enabled && !r1.kill_switch, "r1 was not written");
        assert_eq!(r1.revision, "r1@1");
    }

    /// R17: the shown state survives an apply whose router read failed.
    #[tokio::test]
    async fn failed_read_keeps_the_shown_state() {
        let (service, _, first, _) = two_destinations().await;
        edit_kill_switch(&service, first).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 1);
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.enabled = false);
        service
            .driver()
            .fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
        assert!(service.apply(&BTreeSet::new(), NOW).await.is_err());

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Conflict)]);
        assert!(!rule(&service, "r1").unwrap().enabled, "the edit stays");
    }

    /// R17: a rule deleted in UniFi after the plan was shown is not recreated.
    #[tokio::test]
    async fn rule_deleted_since_shown_is_a_conflict() {
        let (service, _, first, _) = two_destinations().await;
        edit_kill_switch(&service, first).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 1);
        service.driver().external_delete(&RuleId("r1".into()));

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Conflict)]);
        assert_eq!(service.driver().state().rules.len(), 1, "nothing created");
        let destinations = service
            .store()
            .read(|repo| repo.destinations())
            .await
            .unwrap();
        assert!(destinations[0].draft.is_some(), "the draft stays");
    }

    /// The user saw "create again": the rule was already gone then.
    #[tokio::test]
    async fn rule_missing_when_shown_is_created_again() {
        let (service, _, first, _) = two_destinations().await;
        edit_kill_switch(&service, first).await;
        service.driver().external_delete(&RuleId("r1".into()));
        assert_eq!(service.plan(NOW).await.unwrap().len(), 1);

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Applied)]);
        assert_eq!(service.driver().state().rules.len(), 2);
        assert_settled(&service).await;
    }

    #[tokio::test]
    async fn group_edit_whose_destination_conflicts_keeps_group_draft() {
        let (service, g, first, second) = two_destinations().await;
        edit_group(&service, g).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);
        // Someone edits r1 between apply's own router read and its write.
        service
            .driver()
            .external_edit_after_next_read(&RuleId("r1".into()), |r| r.enabled = false);

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.result(&key(first)), Some(&ItemResult::Conflict));
        assert_eq!(report.result(&key(second)), Some(&ItemResult::Applied));
        assert_eq!(rule(&service, "r1").unwrap().sources, members(&["lan"]));
        assert!(group_draft(&service, g).await);
    }

    #[tokio::test]
    async fn apply_reads_the_router_not_the_cache() {
        let (service, g, first, second) = two_destinations().await;
        edit_group(&service, g).await;
        // The cached state, shown as the plan, holds r1's old revision.
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.enabled = false);

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(
            report.items,
            vec![
                (key(first), ItemResult::Conflict),
                (key(second), ItemResult::Applied)
            ]
        );
        assert_eq!(service.driver().state().rules.len(), 2, "no rule created");
        assert_eq!(rule(&service, "r1").unwrap().revision, "r1@1");
    }

    #[tokio::test]
    async fn created_rule_is_not_created_again_from_a_stale_cache() {
        let (service, g, _, _) = two_destinations().await;
        let third = service
            .edit(move |repo| {
                repo.save_destination_draft(
                    None,
                    routed("c.example.com", g),
                    entries(&["198.51.100.1"]),
                )
            })
            .await
            .unwrap();
        // Cached before the create: the new rule is missing from it.
        assert_eq!(service.plan(NOW).await.unwrap().len(), 1);

        let first = service.apply(&BTreeSet::new(), NOW).await.unwrap();
        assert_eq!(first.items, vec![(key(third), ItemResult::Applied)]);
        let second = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(second.items, Vec::new());
        assert_eq!(service.driver().state().rules.len(), 3);
        assert_settled(&service).await;
    }

    /// R18: a create whose reply was lost is linked next time, not made twice.
    #[tokio::test]
    async fn unconfirmed_create_is_linked_not_duplicated() {
        let (service, g, _, _) = two_destinations().await;
        let third = service
            .edit(move |repo| {
                repo.save_destination_draft(
                    None,
                    routed("c.example.com", g),
                    entries(&["198.51.100.1"]),
                )
            })
            .await
            .unwrap();
        assert_eq!(service.plan(NOW).await.unwrap().len(), 1);
        service
            .driver()
            .lose_next_create_reply(DriverError::Unverified("no reply".into()));
        let first = service.apply(&BTreeSet::new(), NOW).await.unwrap();
        assert!(matches!(
            first.result(&key(third)),
            Some(ItemResult::Failed(_))
        ));
        assert_eq!(service.driver().state().rules.len(), 3);

        assert_eq!(service.plan(NOW).await.unwrap().len(), 1);
        let second = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(second.items, vec![(key(third), ItemResult::Applied)]);
        let rules = service.driver().state().rules;
        assert_eq!(rules.len(), 3, "no second rule");
        let linked = service
            .store()
            .read(move |repo| repo.destination_rule(third))
            .await
            .unwrap();
        assert_eq!(linked, rules[2].id);
        assert_eq!(rules[2].revision, "fake-1@0", "linked without a write");
        assert_settled(&service).await;
    }

    #[tokio::test]
    async fn blocked_without_confirmation_is_skipped() {
        let (service, _, first, _) = two_destinations().await;
        service
            .store()
            .write(move |repo| repo.mark_deleted(Entity::Destination(first)))
            .await
            .unwrap();

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert!(matches!(
            report.result(&key(first)),
            Some(ItemResult::Skipped(_))
        ));
        assert_eq!(report.items.len(), 1);
        assert!(rule(&service, "r1").is_some());
        let destinations = service
            .store()
            .read(|repo| repo.destinations())
            .await
            .unwrap();
        assert_eq!(destinations[0].draft, Some(Draft::Delete));
    }

    #[tokio::test]
    async fn confirmed_delete_removes_rule_and_destination() {
        let (service, _, first, second) = two_destinations().await;
        service
            .store()
            .write(move |repo| repo.mark_deleted(Entity::Destination(first)))
            .await
            .unwrap();
        assert_eq!(service.plan(NOW).await.unwrap().len(), 1);

        let confirmed = BTreeSet::from([key(first)]);
        let report = service.apply(&confirmed, NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Applied)]);
        assert!(rule(&service, "r1").is_none());
        assert!(rule(&service, "r2").is_some());
        let destinations = service
            .store()
            .read(|repo| repo.destinations())
            .await
            .unwrap();
        assert_eq!(destinations.len(), 1);
        assert_eq!(destinations[0].applied.as_ref().unwrap().id, second);
        assert_settled(&service).await;
    }

    #[tokio::test]
    async fn local_only_promotes_without_driver_calls() {
        let (service, _, _, _) = two_destinations().await;
        let guests = service
            .store()
            .write(|repo| repo.save_group_draft(None, "Гости".into(), members(&["guest"])))
            .await
            .unwrap();
        let before = service.driver().state();
        for op in [FakeOp::Create, FakeOp::Update, FakeOp::Delete] {
            service
                .driver()
                .fail_next(op, DriverError::Unavailable("must not be called".into()));
        }

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(
            report.items,
            vec![(format!("group:{}", guests.0), ItemResult::Applied)]
        );
        assert_eq!(service.driver().state(), before);
        assert!(!group_draft(&service, guests).await);
        assert_settled(&service).await;
    }

    /// A destination emptied of groups while its rule is already gone from the
    /// router is local only; its stale link must not survive the apply.
    #[tokio::test]
    async fn emptied_destination_without_a_router_rule_drops_the_stale_link() {
        let (service, _, first, _) = two_destinations().await;
        service
            .edit(move |repo| {
                repo.set_active_exit(first, Some(&ExitId(EXIT.into())))?;
                repo.save_destination_draft(
                    Some(first),
                    destination("a.example.com"),
                    entries(&["192.0.2.1"]),
                )
            })
            .await
            .unwrap();
        service.driver().external_delete(&RuleId("r1".into()));
        service.plan(NOW).await.unwrap();

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Applied)]);
        let (rule, exit) = service
            .store()
            .read(move |repo| Ok((repo.destination_rule(first)?, repo.active_exit(first)?)))
            .await
            .unwrap();
        assert_eq!((rule, exit), (None, None));
    }

    #[tokio::test]
    async fn state_is_cached_for_60_seconds() {
        let (service, _, _, _) = two_destinations().await;
        service.state(NOW).await.unwrap();
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.enabled = false);
        let enabled = |state: RouterState| state.rules[0].enabled;
        assert!(enabled(service.state(NOW + 59).await.unwrap()));
        assert!(!enabled(service.state(NOW + 60).await.unwrap()));
        service
            .driver()
            .external_edit(&RuleId("r1".into()), |r| r.enabled = true);
        service.refresh();
        assert!(enabled(service.state(NOW + 60).await.unwrap()));
    }

    /// R19: r2 already carries the group edit; dropping the draft would
    /// leave the router ahead of the model without a word.
    #[tokio::test]
    async fn discard_after_a_partial_apply_is_refused() {
        let (service, g, _, second) = two_destinations().await;
        edit_group(&service, g).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);
        service
            .driver()
            .fail_next(FakeOp::Update, DriverError::Unavailable("timeout".into()));
        service.apply(&BTreeSet::new(), NOW).await.unwrap();

        let refused = service.discard(NOW).await;

        assert!(refused.is_err(), "discard went through");
        assert!(matches!(refused, Err(CoreError::Diverged(ids)) if ids == [second]));
        assert!(group_draft(&service, g).await, "the draft stays");
    }

    /// R19: third went through with a group that never did; discarding would
    /// leave an applied destination pointing at a group that no longer exists.
    #[tokio::test]
    async fn discard_never_strands_an_applied_destination() {
        let (service, _, _, _) = two_destinations().await;
        let (g, third, fourth) = service
            .edit(|repo| {
                let g = repo.save_group_draft(None, "Гости".into(), members(&["guest"]))?;
                let third = repo.save_destination_draft(
                    None,
                    routed("c.example.com", g),
                    entries(&["198.51.100.1"]),
                )?;
                // No addresses yet: fourth is blocked, so the group stays a draft.
                let fourth =
                    repo.save_destination_draft(None, routed("d.example.com", g), Vec::new())?;
                Ok((g, third, fourth))
            })
            .await
            .unwrap();
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);
        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();
        assert_eq!(report.result(&key(third)), Some(&ItemResult::Applied));
        assert!(matches!(
            report.result(&key(fourth)),
            Some(ItemResult::Skipped(_))
        ));
        assert!(group_draft(&service, g).await);

        let refused = service.discard(NOW).await;
        assert!(refused.is_err(), "discard went through");
        assert!(matches!(refused, Err(CoreError::Diverged(ids)) if ids == [third]));
        let groups = service.store().read(|repo| repo.groups()).await.unwrap();
        assert!(
            groups
                .iter()
                .any(|s| s.effective().is_some_and(|v| v.id == g))
        );
    }

    /// R19: imported rules that share a name keep it on the router, while the
    /// second destination's rule is named "X (2)" (R18). Nothing was applied, so the
    /// draft of their shared group is dropped.
    #[tokio::test]
    async fn discard_allowed_with_same_name_imported_rules() {
        let service = Service::new(
            router(vec![
                router_rule("r1", "X", "192.0.2.1"),
                router_rule("r2", "X", "192.0.2.2"),
            ]),
            FakeFetcher::new(),
            Store::open_memory(),
        );
        service.import_if_empty(NOW).await.unwrap();
        let groups = service.store().read(|repo| repo.groups()).await.unwrap();
        let [group] = groups.as_slice() else {
            panic!("both rules share one group: {groups:?}");
        };
        let g = group.applied.as_ref().unwrap().id;
        edit_group(&service, g).await;

        service.discard(NOW).await.unwrap();

        assert!(!group_draft(&service, g).await);
        let names: Vec<String> = service
            .driver()
            .state()
            .rules
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(names, ["X", "X"], "the router is untouched");
    }

    #[tokio::test]
    async fn discard_after_a_failed_apply_drops_drafts() {
        let (service, g, _, _) = two_destinations().await;
        edit_group(&service, g).await;
        assert_eq!(service.plan(NOW).await.unwrap().len(), 2);
        service
            .driver()
            .fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
        assert!(service.apply(&BTreeSet::new(), NOW).await.is_err());

        service.discard(NOW).await.unwrap();

        assert!(!group_draft(&service, g).await);
        assert_settled(&service).await;
    }
    /// Review Focus 2: an applied destination left without groups asks for
    /// its rule's delete; unconfirmed it is skipped and the router untouched.
    #[tokio::test]
    async fn empty_routing_deletes_rule_only_with_confirmation() {
        let (service, _, first, _) = two_destinations().await;
        service
            .edit(move |repo| {
                let exits = vec![ExitId(EXIT.into())];
                repo.save_routing(first, BTreeSet::new(), exits, true, false)
            })
            .await
            .unwrap();
        let plan = service.plan(NOW).await.unwrap();
        assert_eq!(plan.len(), 1);
        assert!(plan[0].needs_confirmation);
        let before = service.driver().state();

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(
            report.items,
            vec![(
                key(first),
                ItemResult::Skipped(vec![Reason::NeedsConfirmation])
            )]
        );
        assert_eq!(service.driver().state(), before, "the router is untouched");

        service.plan(NOW).await.unwrap();
        let report = service
            .apply(&BTreeSet::from([key(first)]), NOW)
            .await
            .unwrap();

        assert_eq!(report.items, vec![(key(first), ItemResult::Applied)]);
        assert!(rule(&service, "r1").is_none());
        let (rule_id, active) = service
            .store()
            .read(move |repo| Ok((repo.destination_rule(first)?, repo.active_exit(first)?)))
            .await
            .unwrap();
        assert_eq!((rule_id, active), (None, None));
        assert_settled(&service).await;
    }

    #[tokio::test]
    async fn apply_remembers_active_exit() {
        let (service, g, _, _) = two_destinations().await;
        let third = service
            .edit(move |repo| {
                repo.save_destination_draft(
                    None,
                    routed("c.example.com", g),
                    entries(&["198.51.100.1"]),
                )
            })
            .await
            .unwrap();
        service.plan(NOW).await.unwrap();

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(third), ItemResult::Applied)]);
        let active = service
            .store()
            .read(move |repo| repo.active_exit(third))
            .await
            .unwrap();
        assert_eq!(active, Some(ExitId(EXIT.into())));
    }

    /// M3: a destination with two exits remembers the exit its rule was
    /// written with, not the first of its list.
    #[tokio::test]
    async fn apply_remembers_active_exit_on_update_with_two_exits() {
        let mut state = router(vec![router_rule("r1", "a.example.com", "192.0.2.1")]).state();
        let mut spare = state.exits[0].clone();
        spare.id = ExitId("wg0".into());
        state.exits.push(spare);
        let service = Service::new(
            FakeDriver::new(state),
            FakeFetcher::new(),
            Store::open_memory(),
        );
        let d = service
            .store()
            .write(|repo| {
                let g = repo.save_group_draft(None, "Дом".into(), members(&["lan"]))?;
                repo.promote(Entity::Group(g))?;
                let two = Destination {
                    exits: vec![ExitId("wg0".into()), ExitId(EXIT.into())],
                    ..routed("a.example.com", g)
                };
                let d = repo.save_destination_draft(None, two, entries(&["192.0.2.1"]))?;
                repo.promote(Entity::Destination(d))?;
                repo.set_destination_rule(d, Some(&RuleId("r1".into())))?;
                Ok(d)
            })
            .await
            .unwrap();
        edit_kill_switch(&service, d).await;
        service.plan(NOW).await.unwrap();

        let report = service.apply(&BTreeSet::new(), NOW).await.unwrap();

        assert_eq!(report.items, vec![(key(d), ItemResult::Applied)]);
        assert_eq!(
            rule(&service, "r1").unwrap().exit,
            ExitId(EXIT.into()),
            "the live connected exit stays"
        );
        let active = service
            .store()
            .read(move |repo| repo.active_exit(d))
            .await
            .unwrap();
        assert_eq!(active, Some(ExitId(EXIT.into())));
    }
}
