//! First-run import: turns the router's existing rules into groups and destinations.

use std::collections::BTreeSet;

use super::{CoreError, ipcheck::CHECK_RULE};
use crate::{
    driver::{RouterRule, RouterState, RuleTarget},
    model::{
        AddressEntry, Destination, DestinationId, DestinationKind, Group, GroupId, Members, Origin,
        Ports, Timestamp, validate_name,
    },
    store::{Draft, Entity, Repo, Store, StoreError},
};

const ALL_DEVICES_GROUP: &str = "All devices";
const UNKNOWN_SOURCES: &str = "rule sources not recognized";
/// The marker 0.0.2 gave a placeholder, which it linked to no rule.
const UNKNOWN_SOURCES_0_0_2: &str = "источники правила не распознаны";
const UNNAMED_RULE: &str = "Unnamed rule";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub groups: usize,
    pub destinations: usize,
    pub read_only: usize,
}

/// Imports every router rule as an applied destination linked to it, unless the store
/// already has data. UniFork's own check rules are not imported.
pub async fn import_if_empty(
    store: &Store,
    state: &RouterState,
    now: Timestamp,
) -> Result<ImportReport, CoreError> {
    let rules: Vec<RouterRule> = state
        .rules
        .iter()
        .filter(|rule| rule.name != CHECK_RULE)
        .cloned()
        .collect();
    let report = store
        .write(move |repo| {
            if !repo.is_empty()? {
                return Ok(ImportReport::default());
            }
            Ok(import_rules(repo, &rules, now, Vec::new(), 0)?.0)
        })
        .await?;
    Ok(report)
}

/// Imports rules made on the router after the first import, as that import
/// would have: a rule whose sources match an applied group joins it. Returns
/// the new destinations.
pub(super) fn import_new_rules(
    repo: &Repo,
    rules: &[RouterRule],
    now: Timestamp,
) -> Result<Vec<DestinationId>, StoreError> {
    let numbered = repo
        .groups()?
        .into_iter()
        .filter_map(|g| g.applied)
        .filter_map(|g| g.name.strip_prefix("Group ")?.parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    let groups = joinable_groups(repo)?
        .into_iter()
        .map(|g| (g.members, g.id))
        .collect();
    Ok(import_rules(repo, rules, now, groups, numbered)?.1)
}

/// Whether `destination` stands for a rule whose sources UniFork could not read.
pub(super) fn is_placeholder(destination: &Destination) -> bool {
    matches!(
        destination.read_only.as_deref(),
        Some(UNKNOWN_SOURCES | UNKNOWN_SOURCES_0_0_2)
    )
}

/// The placeholder destination of `rule`: the one linked to it, else one
/// 0.0.2 made, which has the rule's name and no link.
fn placeholder_of(repo: &Repo, rule: &RouterRule) -> Result<Option<Destination>, StoreError> {
    let Some(rule_id) = &rule.id else {
        return Ok(None);
    };
    let mut unlinked = None;
    for stored in repo.destinations()? {
        let Some(destination) = stored.applied.filter(is_placeholder) else {
            continue;
        };
        match repo.destination_rule(destination.id)? {
            Some(linked) if linked == *rule_id => return Ok(Some(destination)),
            None if unlinked.is_none() && named_by_0_0_2(&destination, rule) => {
                unlinked = Some(destination);
            }
            _ => {}
        }
    }
    Ok(unlinked)
}

/// Whether 0.0.2 gave `destination` the name of `rule`. Its name for a rule
/// with no usable name of its own was "Правило <id>".
fn named_by_0_0_2(destination: &Destination, rule: &RouterRule) -> bool {
    let legacy = || match (&rule.id, validate_name(&rule.name)) {
        (Some(id), Err(_)) => {
            destination.read_only.as_deref() == Some(UNKNOWN_SOURCES_0_0_2)
                && destination
                    .name
                    .chars()
                    .eq(format!("Правило {}", id.0).chars().take(100))
        }
        _ => false,
    };
    destination.name == rule_name(rule) || legacy()
}

/// The applied groups a writable destination may join. R20: a read-only
/// destination's group is its own, as a shared group's draft would wait on
/// that never-written destination forever.
pub(super) fn joinable_groups(repo: &Repo) -> Result<Vec<Group>, StoreError> {
    let held: BTreeSet<GroupId> = repo
        .destinations()?
        .into_iter()
        .flat_map(|s| {
            let draft = match s.draft {
                Some(Draft::Upsert(d)) => Some(d),
                _ => None,
            };
            [s.applied, draft]
        })
        .flatten()
        .filter(|d| d.read_only.is_some())
        .flat_map(|d| d.groups)
        .collect();
    Ok(repo
        .groups()?
        .into_iter()
        .filter_map(|g| g.applied)
        .filter(|g| !held.contains(&g.id))
        .collect())
}

/// `groups` are the groups a rule may join by its sources; `numbered` is the
/// last "Group N" taken.
fn import_rules(
    repo: &Repo,
    rules: &[RouterRule],
    now: Timestamp,
    mut groups: Vec<(Members, GroupId)>,
    mut numbered: usize,
) -> Result<(ImportReport, Vec<DestinationId>), StoreError> {
    let mut report = ImportReport::default();
    let mut imported = Vec::new();
    let first_numbered = numbered;

    for rule in rules {
        // A rule imported while its sources were unknown is linked to its placeholder.
        let placeholder = placeholder_of(repo, rule)?;
        if matches!(&rule.sources, Members::Some { networks, devices } if networks.is_empty() && devices.is_empty())
        {
            if let Some(mut placeholder) = placeholder {
                if placeholder.read_only.as_deref() != Some(UNKNOWN_SOURCES) {
                    placeholder.read_only = Some(UNKNOWN_SOURCES.to_string());
                    repo.adopt_destination(placeholder.clone(), None)?;
                }
                repo.set_destination_rule(placeholder.id, rule.id.as_ref())?;
                continue;
            }
            let (mut destination, _) = destination_of(rule, now);
            destination.kind = DestinationKind::Addresses;
            destination.domains.clear();
            destination.read_only = Some(UNKNOWN_SOURCES.to_string());
            let id = repo.save_destination_draft(None, destination, Vec::new())?;
            repo.promote(Entity::Destination(id))?;
            // Linked, so the router watch does not take it for a new rule.
            if let Some(rule_id) = &rule.id {
                repo.set_destination_rule(id, Some(rule_id))?;
            }
            report.destinations += 1;
            report.read_only += 1;
            imported.push(id);
            continue;
        }
        let (mut destination, addresses) = destination_of(rule, now);
        // R20: a read-only rule gets a group of its own. Its destination is
        // never written, so a shared group's draft would wait on it forever.
        let read_only = destination.read_only.is_some();
        let shared = groups
            .iter()
            .find(|(members, _)| !read_only && *members == rule.sources);
        let group = match shared {
            Some((_, id)) => *id,
            None => {
                let name = if rule.sources == Members::All {
                    ALL_DEVICES_GROUP.to_string()
                } else {
                    numbered += 1;
                    format!("Group {numbered}")
                };
                let id = repo.save_group_draft(None, name, rule.sources.clone())?;
                repo.promote(Entity::Group(id))?;
                if !read_only {
                    groups.push((rule.sources.clone(), id));
                }
                report.groups += 1;
                id
            }
        };

        if read_only {
            report.read_only += 1;
        }
        destination.groups.insert(group);
        destination.exits = vec![rule.exit.clone()];
        destination.enabled = rule.enabled;
        destination.kill_switch = rule.kill_switch;
        let id = match placeholder {
            // The router now names sources UniFork reads: the placeholder
            // becomes the rule's destination.
            Some(placeholder) => {
                destination.id = placeholder.id;
                repo.adopt_destination(destination, Some(&addresses))?;
                placeholder.id
            }
            None => {
                let id = repo.save_destination_draft(None, destination, addresses)?;
                repo.promote(Entity::Destination(id))?;
                id
            }
        };
        // The active exit is the exit of a rule UniFork is linked to.
        if let Some(rule_id) = &rule.id {
            repo.set_destination_rule(id, Some(rule_id))?;
            repo.set_active_exit(id, Some(&rule.exit))?;
        }
        report.destinations += 1;
        imported.push(id);
    }

    if numbered > first_numbered {
        repo.set_setting("rename_suggested", serde_json::json!(true))?;
    }
    Ok((report, imported))
}

/// The rule's own name when the model accepts it, otherwise a name derived from its id.
pub(super) fn rule_name(rule: &RouterRule) -> String {
    if let Ok(name) = validate_name(&rule.name) {
        return name;
    }
    match &rule.id {
        Some(id) => {
            let text: String = format!("Rule {}", id.0).chars().take(100).collect();
            validate_name(&text).unwrap_or_else(|_| UNNAMED_RULE.to_string())
        }
        None => UNNAMED_RULE.to_string(),
    }
}

fn destination_of(rule: &RouterRule, now: Timestamp) -> (Destination, Vec<AddressEntry>) {
    let mut destination = Destination {
        id: DestinationId(0),
        name: rule_name(rule),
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
    };
    let mut addresses = Vec::new();
    match &rule.target {
        RuleTarget::Everything => destination.kind = DestinationKind::Everything,
        RuleTarget::Addresses { values, ports } => {
            destination.ports = ports.clone();
            addresses = values
                .iter()
                .map(|value| AddressEntry {
                    value: value.clone(),
                    origin: Origin::Imported,
                    comment: String::new(),
                    first_seen: now,
                    last_confirmed: now,
                    watch_domain: None,
                })
                .collect();
        }
        RuleTarget::RouterDomains { domains, ports } => {
            destination.kind = DestinationKind::RouterDomains;
            destination.domains = domains.clone();
            destination.ports = ports.clone();
        }
        RuleTarget::Unsupported { summary } => destination.read_only = Some(summary.clone()),
    }
    (destination, addresses)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::Value;

    use super::*;
    use crate::{
        driver::unifi::state_from_responses,
        model::{AddressValue, ExitId, Group, Mac, NetworkId, RuleId},
    };

    fn fixture(text: &str) -> Vec<Value> {
        serde_json::from_str(text).unwrap()
    }

    fn state() -> RouterState {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/unifi/");
        let read = |name: &str| fixture(&std::fs::read_to_string(format!("{dir}{name}")).unwrap());
        state_from_responses(
            &read("networkconf.json"),
            &read("clients.json"),
            &read("trafficroutes.json"),
            &read("vpn_connections.json"),
            &read("devices.json"),
        )
    }

    fn rule(id: &str, name: &str, sources: Members, target: RuleTarget) -> RouterRule {
        RouterRule {
            id: Some(RuleId(id.into())),
            name: name.into(),
            enabled: true,
            kill_switch: false,
            sources,
            target,
            exit: ExitId("wan-a".into()),
            revision: String::new(),
        }
    }

    fn lan() -> Members {
        Members::some([NetworkId("lan".into())], []).unwrap()
    }

    fn state_of(rules: Vec<RouterRule>) -> RouterState {
        RouterState {
            networks: Vec::new(),
            clients: Vec::new(),
            exits: Vec::new(),
            rules,
        }
    }

    fn addresses_target() -> RuleTarget {
        RuleTarget::Addresses {
            values: vec![AddressValue::parse("192.0.2.0/24").unwrap()],
            ports: Ports::parse("443").unwrap(),
        }
    }

    /// (groups, destinations, address entries per destination id) of an applied store.
    async fn snapshot(
        store: &Store,
    ) -> (
        Vec<Group>,
        Vec<Destination>,
        Vec<(DestinationId, Vec<AddressEntry>)>,
    ) {
        store
            .read(|r| {
                let groups = r
                    .groups()?
                    .into_iter()
                    .map(|g| g.applied.unwrap())
                    .collect();
                let destinations: Vec<Destination> = r
                    .destinations()?
                    .into_iter()
                    .map(|d| d.applied.unwrap())
                    .collect();
                let mut addresses = Vec::new();
                for d in &destinations {
                    addresses.push((d.id, r.addresses(d.id)?));
                }
                Ok((groups, destinations, addresses))
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn fixture_rules_with_equal_sources_share_one_group() {
        let store = Store::open_memory();
        let report = import_if_empty(&store, &state(), 1000).await.unwrap();
        // 4-network group, the lab group, and the ALL_CLIENTS region rule's own group.
        assert_eq!(
            report,
            ImportReport {
                groups: 3,
                destinations: 6,
                read_only: 1
            }
        );
        let (groups, destinations, addresses) = snapshot(&store).await;
        let names: Vec<_> = groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Group 1", "Group 2", "All devices"]);
        let suggested = store.read(|r| r.setting("rename_suggested")).await.unwrap();
        assert_eq!(
            suggested,
            Some(serde_json::json!(true)),
            "numbered groups ask for names"
        );
        let nets =
            |ids: &[&str]| Members::some(ids.iter().map(|i| NetworkId((*i).into())), []).unwrap();
        assert_eq!(
            groups[0].members,
            nets(&["lan-guests", "lan-iot", "lan-kids", "lan-office"])
        );
        assert_eq!(
            groups[1].members,
            Members::some(
                [NetworkId("lan-lab".into())],
                [Mac::parse("02:00:00:00:00:01").unwrap()]
            )
            .unwrap()
        );
        assert_eq!(groups[2].members, Members::All);

        let state = state();
        let group_of = |rule_id: &str| {
            let index = state
                .rules
                .iter()
                .position(|r| r.id.as_ref().unwrap().0 == rule_id)
                .unwrap();
            let groups = &destinations[index].groups;
            assert_eq!(groups.len(), 1, "{rule_id}");
            *groups.first().unwrap()
        };
        for id in ["rule-ip-2", "rule-ip-3", "rule-domain"] {
            assert_eq!(group_of(id), group_of("rule-ip-1"), "{id}");
        }
        assert_eq!(group_of("rule-ip-1"), groups[0].id);
        assert_eq!(group_of("rule-internet"), groups[1].id);
        assert_eq!(group_of("rule-region"), groups[2].id);

        for (rule, destination) in state.rules.iter().zip(&destinations) {
            assert_eq!(destination.name, rule.name);
            assert_eq!(destination.exits, std::slice::from_ref(&rule.exit));
            assert_eq!(destination.enabled, rule.enabled);
            assert_eq!(destination.kill_switch, rule.kill_switch);
        }
        let kinds: Vec<_> = destinations.iter().map(|d| d.kind).collect();
        assert_eq!(
            kinds,
            [
                DestinationKind::Addresses,
                DestinationKind::Addresses,
                DestinationKind::Addresses,
                DestinationKind::RouterDomains,
                DestinationKind::Everything,
                DestinationKind::Addresses,
            ]
        );
        assert!(!destinations[3].domains.is_empty());
        let region = &destinations[5];
        assert!(region.read_only.is_some());
        assert!(addresses[5].1.is_empty());
        assert!(!addresses[0].1.is_empty());
    }

    #[tokio::test]
    async fn target_kinds_map_to_destinations() {
        let ports = Ports::parse("443").unwrap();
        let state = state_of(vec![
            rule("r1", "Addr", lan(), addresses_target()),
            rule(
                "r2",
                "Dom",
                lan(),
                RuleTarget::RouterDomains {
                    domains: vec!["example.com".into()],
                    ports: ports.clone(),
                },
            ),
            rule("r3", "All", Members::All, RuleTarget::Everything),
            rule(
                "r4",
                "Region",
                Members::All,
                RuleTarget::Unsupported {
                    summary: "region".into(),
                },
            ),
        ]);
        let store = Store::open_memory();
        let report = import_if_empty(&store, &state, 7).await.unwrap();
        assert_eq!(
            report,
            ImportReport {
                groups: 3,
                destinations: 4,
                read_only: 1
            }
        );
        let (groups, d, addresses) = snapshot(&store).await;
        assert_eq!(groups[1].name, "All devices");
        assert_eq!(groups[1].members, Members::All);
        // R20: the read-only region rule has a group of its own.
        assert_eq!(groups[2].members, Members::All);
        assert_ne!(d[2].groups, d[3].groups);
        assert_eq!(d[0].kind, DestinationKind::Addresses);
        assert_eq!(d[0].ports, ports);
        assert_eq!(addresses[0].1.len(), 1);
        assert_eq!(d[1].kind, DestinationKind::RouterDomains);
        assert_eq!(d[1].domains, ["example.com"]);
        assert_eq!(d[1].ports, ports);
        assert!(addresses[1].1.is_empty());
        assert_eq!(d[2].kind, DestinationKind::Everything);
        assert_eq!(d[3].kind, DestinationKind::Addresses);
        assert_eq!(d[3].read_only.as_deref(), Some("region"));
        assert!(addresses[3].1.is_empty());
    }

    #[tokio::test]
    async fn destination_copies_exit_enabled_and_kill_switch() {
        let mut r = rule("r1", "A", lan(), addresses_target());
        r.enabled = false;
        r.kill_switch = true;
        r.exit = ExitId("vpn-1".into());
        let store = Store::open_memory();
        import_if_empty(&store, &state_of(vec![r]), 7)
            .await
            .unwrap();
        let (_, d, _) = snapshot(&store).await;
        assert_eq!(d[0].exits, [ExitId("vpn-1".into())]);
        assert!(!d[0].enabled);
        assert!(d[0].kill_switch);
        let active = store.read(|r| r.active_exit(DestinationId(1))).await;
        assert_eq!(active.unwrap(), Some(ExitId("vpn-1".into())));
    }

    #[tokio::test]
    async fn import_without_rule_id_sets_no_active_exit() {
        let r = RouterRule {
            id: None,
            ..rule("r1", "A", lan(), addresses_target())
        };
        let store = Store::open_memory();
        import_if_empty(&store, &state_of(vec![r]), 7)
            .await
            .unwrap();
        let (active, linked) = store
            .read(|r| {
                Ok((
                    r.active_exit(DestinationId(1))?,
                    r.destination_rule(DestinationId(1))?,
                ))
            })
            .await
            .unwrap();
        assert_eq!(active, None);
        assert_eq!(linked, None);
    }

    #[tokio::test]
    async fn unusable_rule_name_gets_a_fallback() {
        let state = state_of(vec![
            rule("r1", "  ", lan(), addresses_target()),
            rule("r2", &"x".repeat(101), lan(), addresses_target()),
            RouterRule {
                id: None,
                ..rule("r3", "a\nb", lan(), addresses_target())
            },
        ]);
        let store = Store::open_memory();
        let report = import_if_empty(&store, &state, 7).await.unwrap();
        assert_eq!(report.destinations, 3);
        let (_, d, _) = snapshot(&store).await;
        let names: Vec<_> = d.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Rule r1", "Rule r2", "Unnamed rule"]);
    }

    #[tokio::test]
    async fn rule_with_unrecognised_sources_is_read_only_without_routing() {
        let empty = Members::Some {
            networks: Default::default(),
            devices: Default::default(),
        };
        let state = state_of(vec![
            rule("r1", "Broken", empty, addresses_target()),
            rule("r2", "Fine", lan(), addresses_target()),
        ]);
        let store = Store::open_memory();
        let report = import_if_empty(&store, &state, 7).await.unwrap();
        assert_eq!(
            report,
            ImportReport {
                groups: 1,
                destinations: 2,
                read_only: 1
            }
        );
        let (groups, d, addresses) = snapshot(&store).await;
        assert_eq!(groups.len(), 1);
        assert!(d[0].groups.is_empty() && d[0].exits.is_empty());
        assert_eq!(d[1].groups, BTreeSet::from([groups[0].id]));
        assert_eq!(
            d[0].read_only.as_deref(),
            Some("rule sources not recognized")
        );
        assert_eq!(d[0].kind, DestinationKind::Addresses);
        assert!(addresses[0].1.is_empty());
    }

    /// A placeholder as 0.0.2 imported it: its own marker and no rule link.
    async fn placeholder_0_0_2(store: &Store, name: &str) -> DestinationId {
        let name = name.to_string();
        store
            .write(move |repo| {
                let (mut destination, _) =
                    destination_of(&rule("r1", "Broken", lan(), addresses_target()), 1);
                destination.name = name;
                destination.kind = DestinationKind::Addresses;
                destination.domains.clear();
                destination.read_only = Some(UNKNOWN_SOURCES_0_0_2.to_string());
                let id = repo.save_destination_draft(None, destination, Vec::new())?;
                repo.promote(Entity::Destination(id))?;
                Ok(id)
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_placeholder_from_0_0_2_is_linked_not_made_again() {
        let empty = Members::Some {
            networks: Default::default(),
            devices: Default::default(),
        };
        let store = Store::open_memory();
        let old = placeholder_0_0_2(&store, "Broken").await;
        let broken = rule("r1", "Broken", empty, addresses_target());

        let imported = store
            .write(move |repo| import_new_rules(repo, &[broken], 7))
            .await
            .unwrap();

        assert_eq!(imported, []);
        let (_, d, _) = snapshot(&store).await;
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].read_only.as_deref(), Some(UNKNOWN_SOURCES));
        let linked = store.read(move |r| r.destination_rule(old)).await.unwrap();
        assert_eq!(linked, Some(RuleId("r1".into())));
    }

    #[tokio::test]
    async fn a_placeholder_0_0_2_named_after_an_unnamed_rule_is_linked() {
        let empty = Members::Some {
            networks: Default::default(),
            devices: Default::default(),
        };
        let store = Store::open_memory();
        let old = placeholder_0_0_2(&store, "Правило r1").await;
        let unnamed = rule("r1", "", empty, addresses_target());

        let imported = store
            .write(move |repo| import_new_rules(repo, &[unnamed], 7))
            .await
            .unwrap();

        assert_eq!(imported, []);
        let (_, d, _) = snapshot(&store).await;
        assert_eq!(d.len(), 1);
        let linked = store.read(move |r| r.destination_rule(old)).await.unwrap();
        assert_eq!(linked, Some(RuleId("r1".into())));
    }

    #[tokio::test]
    async fn a_placeholder_from_0_0_2_takes_its_rule_once_the_sources_read() {
        let store = Store::open_memory();
        let old = placeholder_0_0_2(&store, "Broken").await;
        let fixed = rule("r1", "Broken", lan(), addresses_target());

        let imported = store
            .write(move |repo| import_new_rules(repo, &[fixed], 7))
            .await
            .unwrap();

        assert_eq!(imported, [old]);
        let (_, d, _) = snapshot(&store).await;
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].read_only, None);
    }

    #[tokio::test]
    async fn an_import_with_no_numbered_group_suggests_no_rename() {
        let mut only_all = state();
        only_all.rules.retain(|r| r.sources == Members::All);
        assert!(!only_all.rules.is_empty());
        let store = Store::open_memory();
        import_if_empty(&store, &only_all, 1000).await.unwrap();
        let suggested = store.read(|r| r.setting("rename_suggested")).await.unwrap();
        assert_eq!(suggested, None);
    }

    #[tokio::test]
    async fn non_empty_store_blocks_import() {
        let store = Store::open_memory();
        store
            .write(|r| r.save_group_draft(None, "Draft".into(), lan()).map(|_| ()))
            .await
            .unwrap();
        let report = import_if_empty(&store, &state(), 1000).await.unwrap();
        assert_eq!(report, ImportReport::default());
        let (groups, destinations, setting) = store
            .read(|r| {
                Ok((
                    r.groups()?,
                    r.destinations()?,
                    r.setting("rename_suggested")?,
                ))
            })
            .await
            .unwrap();
        assert_eq!(groups.len(), 1);
        assert!(destinations.is_empty());
        assert_eq!(setting, None);
    }

    #[tokio::test]
    async fn failure_mid_import_leaves_store_empty() {
        // A reversed range is constructible but rejected by the store's address check.
        let bad = RuleTarget::Addresses {
            values: vec![AddressValue::Range(
                "192.0.2.9".parse().unwrap(),
                "192.0.2.1".parse().unwrap(),
            )],
            ports: Ports::default(),
        };
        let state = state_of(vec![
            rule("r1", "Fine", lan(), addresses_target()),
            rule("r2", "Bad", lan(), bad),
        ]);
        let store = Store::open_memory();
        assert!(import_if_empty(&store, &state, 7).await.is_err());
        assert!(store.read(|r| r.is_empty()).await.unwrap());
        assert_eq!(
            store.read(|r| r.setting("rename_suggested")).await.unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn import_is_idempotent() {
        let store = Store::open_memory();
        import_if_empty(&store, &state(), 1000).await.unwrap();
        let second = import_if_empty(&store, &state(), 2000).await.unwrap();
        assert_eq!(second, ImportReport::default());
        assert_eq!(store.read(|r| r.destinations()).await.unwrap().len(), 6);
    }

    #[tokio::test]
    async fn imported_addresses_have_origin_imported() {
        let store = Store::open_memory();
        import_if_empty(&store, &state(), 1000).await.unwrap();
        let (destinations, entries) = store
            .read(|r| {
                let destinations = r.destinations()?;
                let mut entries = Vec::new();
                for d in &destinations {
                    entries.extend(r.addresses(d.applied.as_ref().unwrap().id)?);
                }
                Ok((destinations, entries))
            })
            .await
            .unwrap();
        assert!(!entries.is_empty());
        assert!(entries.iter().all(|e| e.origin == Origin::Imported
            && e.first_seen == 1000
            && e.last_confirmed == 1000));
        let read_only: Vec<_> = destinations
            .iter()
            .filter(|d| d.applied.as_ref().unwrap().read_only.is_some())
            .collect();
        assert_eq!(read_only.len(), 1);
    }

    #[tokio::test]
    async fn destination_keeps_router_rule_id() {
        let store = Store::open_memory();
        import_if_empty(&store, &state(), 1000).await.unwrap();
        let rule_ids = store
            .read(|r| {
                let mut ids = Vec::new();
                for d in r.destinations()? {
                    ids.push(r.destination_rule(d.applied.unwrap().id)?.unwrap().0);
                }
                Ok(ids)
            })
            .await
            .unwrap();
        assert_eq!(rule_ids.len(), 6);
        assert!(rule_ids.contains(&"rule-region".to_string()));
    }

    /// R20: a read-only rule never shares its group, or a draft of that
    /// group would wait forever on a destination UniFork never writes.
    #[tokio::test]
    async fn read_only_rules_get_groups_of_their_own() {
        let store = Store::open_memory();
        let region = || RuleTarget::Unsupported {
            summary: "регион".into(),
        };
        let rules = vec![
            rule("r1", "Регион", lan(), region()),
            rule("r2", "Сайт", lan(), addresses_target()),
            rule("r3", "Регион 2", lan(), region()),
            rule("r4", "Сайт 2", lan(), addresses_target()),
        ];

        let report = import_if_empty(&store, &state_of(rules), 1000)
            .await
            .unwrap();

        assert_eq!(report.groups, 3);
        assert_eq!(report.read_only, 2);
        let (groups, d, _) = snapshot(&store).await;
        assert!(groups.iter().all(|g| g.members == lan()));
        let group_of: Vec<GroupId> = d.iter().map(|d| *d.groups.first().unwrap()).collect();
        assert_eq!(group_of[1], group_of[3], "writable rules share a group");
        assert_ne!(group_of[0], group_of[1]);
        assert_ne!(group_of[2], group_of[1]);
        assert_ne!(group_of[0], group_of[2]);
    }
}
