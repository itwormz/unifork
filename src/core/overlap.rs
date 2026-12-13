//! Destinations whose rules catch the same traffic and send it to different
//! exits. UniFi does not document which of two such rules wins, so each
//! overlap carries a forecast by how gateways behave in practice: a rule for a
//! device before one for its network, a network before all devices, then an
//! address before a domain before all traffic. Equal rules get no forecast.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::{
    Service,
    events::{self, kind},
    plan::EffectiveModel,
};
use crate::{
    driver::{RouterClient, RouterDriver, RouterState},
    fetch::Fetcher,
    model::{
        AddressEntry, Destination, DestinationId, DestinationKind, Group, GroupId, Level, Mac,
        Members, NetworkId, Origin, Timestamp, overlapping_pairs,
    },
};

/// How many shared domains or addresses an overlap names.
const SAMPLES: usize = 10;

/// One destination as its router rule catches traffic.
pub struct Side<'a> {
    pub destination: &'a Destination,
    /// What the rule holds: the resolved, listed or typed addresses.
    pub addresses: &'a [AddressEntry],
}

/// Who an overlap concerns: one device, one network or every device.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    All,
    Network(NetworkId),
    Device(Mac),
}

/// Why the forecast picks the winner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    DeviceOverNetwork,
    DeviceOverAll,
    NetworkOverAll,
    AddressOverDomain,
    AddressOverEverything,
    DomainOverEverything,
}

impl Why {
    pub fn code(self) -> &'static str {
        match self {
            Why::DeviceOverNetwork => "device_over_network",
            Why::DeviceOverAll => "device_over_all",
            Why::NetworkOverAll => "network_over_all",
            Why::AddressOverDomain => "address_over_domain",
            Why::AddressOverEverything => "address_over_everything",
            Why::DomainOverEverything => "domain_over_everything",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Overlap {
    pub a: DestinationId,
    pub b: DestinationId,
    pub who: Vec<Who>,
    /// Shared domains, at most `SAMPLES`.
    pub domains: Vec<String>,
    /// Shared addresses no domain names, at most `SAMPLES`.
    pub addresses: Vec<String>,
    /// Both rules catch all traffic.
    pub everything: bool,
    /// The rule that likely wins; `None` when they are equal.
    pub winner: Option<DestinationId>,
    pub why: Option<Why>,
}

/// The overlaps once the drafts are applied: what the map and the plan show.
pub fn of_effective(model: &EffectiveModel, clients: &[RouterClient]) -> Vec<Overlap> {
    let groups = model
        .groups
        .iter()
        .filter_map(|(id, s)| Some((*id, s.effective()?.clone())))
        .collect();
    let sides: Vec<Side<'_>> = model
        .destinations
        .values()
        .filter_map(|entry| {
            Some(Side {
                destination: entry.stored.effective()?,
                addresses: &entry.addresses,
            })
        })
        .collect();
    find(&sides, &groups, clients)
}

/// The overlaps of the rules applied to the router.
pub fn of_applied(model: &EffectiveModel, clients: &[RouterClient]) -> Vec<Overlap> {
    let groups = model
        .groups
        .iter()
        .filter_map(|(id, s)| Some((*id, s.applied.clone()?)))
        .collect();
    let sides: Vec<Side<'_>> = model
        .destinations
        .values()
        .filter_map(|entry| {
            Some(Side {
                destination: entry.stored.applied.as_ref()?,
                addresses: &entry.applied_addresses,
            })
        })
        .collect();
    find(&sides, &groups, clients)
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    /// Journals each overlap of the applied destinations once, when it
    /// appears: after an apply or when refreshed addresses meet another
    /// rule's. One that goes away is news again if it comes back. The first
    /// look after start only sets the baseline.
    pub async fn note_overlaps(&self, now: Timestamp, state: &RouterState) {
        let model = match self.store.read(EffectiveModel::load).await {
            Ok(model) => model,
            Err(error) => {
                eprintln!("overlaps: {error}");
                return;
            }
        };
        let overlaps = of_applied(&model, &state.clients);
        let news: Vec<&Overlap> = {
            let mut watch = self.watch();
            let seen: BTreeSet<_> = overlaps.iter().map(|o| (o.a, o.b)).collect();
            let news = match &watch.overlaps {
                Some(known) => overlaps
                    .iter()
                    .filter(|o| !known.contains(&(o.a, o.b)))
                    .collect(),
                None => Vec::new(),
            };
            watch.overlaps = Some(seen);
            news
        };
        for o in news {
            let name = |id: DestinationId| {
                model
                    .name_of(&format!("destination:{}", id.0))
                    .unwrap_or_default()
            };
            let (a, b) = (name(o.a), name(o.b));
            let mut params = events::params(Some(&a), None);
            params.insert("other".into(), b.clone());
            let text = match (o.winner, o.why) {
                (Some(winner), Some(why)) => {
                    let winner = name(winner);
                    params.insert("winner".into(), winner.clone());
                    params.insert("why".into(), why.code().into());
                    params = events::variant(params, "forecast");
                    format!("\"{a}\" overlaps \"{b}\": \"{winner}\" likely wins")
                }
                _ => {
                    params = events::variant(params, "unknown");
                    format!("\"{a}\" overlaps \"{b}\": the router decides which rule wins")
                }
            };
            let object = format!("destination:{}", o.a.0);
            self.record(now, Level::Warn, kind::OVERLAP, &object, params, text)
                .await;
        }
    }
}

/// Every pair of `sides` that overlaps, `a` before `b` by id.
pub fn find(
    sides: &[Side<'_>],
    groups: &BTreeMap<GroupId, Group>,
    clients: &[RouterClient],
) -> Vec<Overlap> {
    let network_of: BTreeMap<&Mac, &NetworkId> = clients
        .iter()
        .filter_map(|c| Some((&c.mac, c.network.as_ref()?)))
        .collect();
    let mut rules: Vec<Rule<'_>> = sides
        .iter()
        .filter(|side| {
            let d = side.destination;
            d.enabled && !d.groups.is_empty() && !d.exits.is_empty()
        })
        .map(|side| Rule::new(side, groups))
        .collect();
    rules.sort_by_key(|rule| rule.side.destination.id);
    let mut out = Vec::new();
    for (i, a) in rules.iter().enumerate() {
        for b in &rules[i + 1..] {
            if let Some(overlap) = overlap(a, b, &network_of) {
                out.push(overlap);
            }
        }
    }
    out
}

/// A side with its sources gathered from its groups.
struct Rule<'a> {
    side: &'a Side<'a>,
    all: bool,
    networks: BTreeSet<&'a NetworkId>,
    devices: BTreeSet<&'a Mac>,
}

impl<'a> Rule<'a> {
    fn new(side: &'a Side<'a>, groups: &'a BTreeMap<GroupId, Group>) -> Rule<'a> {
        let mut rule = Rule {
            side,
            all: false,
            networks: BTreeSet::new(),
            devices: BTreeSet::new(),
        };
        for group in side
            .destination
            .groups
            .iter()
            .filter_map(|id| groups.get(id))
        {
            match &group.members {
                Members::All => rule.all = true,
                Members::Some { networks, devices } => {
                    rule.networks.extend(networks);
                    rule.devices.extend(devices);
                }
            }
        }
        rule
    }

    /// How specifically the rule names `who`: device 2, network 1, all 0.
    fn source_rank(&self, who: &Who, network_of: &BTreeMap<&Mac, &NetworkId>) -> u8 {
        match who {
            Who::Device(mac) if self.devices.contains(mac) => 2,
            Who::Device(mac)
                if network_of
                    .get(mac)
                    .is_some_and(|n| self.networks.contains(n)) =>
            {
                1
            }
            Who::Network(network) if self.networks.contains(network) => 1,
            _ => 0,
        }
    }

    /// How specifically the rule names its traffic: addresses 2, domains 1, all 0.
    fn target_rank(&self) -> u8 {
        match self.side.destination.kind {
            DestinationKind::Everything => 0,
            DestinationKind::RouterDomains => 1,
            DestinationKind::Domains | DestinationKind::Addresses | DestinationKind::List => 2,
        }
    }

    /// Whether the rule catches `who`.
    fn catches(&self, who: &Who, network_of: &BTreeMap<&Mac, &NetworkId>) -> bool {
        self.all || self.source_rank(who, network_of) > 0
    }

    /// Everyone the rule names, most specific first.
    fn named(&self) -> Vec<Who> {
        if self.all {
            return vec![Who::All];
        }
        let devices = self.devices.iter().map(|&mac| Who::Device(mac.clone()));
        let networks = self.networks.iter().map(|&n| Who::Network(n.clone()));
        devices.chain(networks).collect()
    }
}

fn overlap(a: &Rule<'_>, b: &Rule<'_>, network_of: &BTreeMap<&Mac, &NetworkId>) -> Option<Overlap> {
    let (da, db) = (a.side.destination, b.side.destination);
    if da.exits == db.exits || !da.ports.overlaps(&db.ports) {
        return None;
    }
    let who = shared_sources(a, b, network_of);
    if who.is_empty() {
        return None;
    }
    let what = shared_targets(a, b)?;
    let (winner, why) = forecast(a, b, &who, network_of);
    Some(Overlap {
        a: da.id,
        b: db.id,
        who,
        domains: what.domains,
        addresses: what.addresses,
        everything: what.everything,
        winner,
        why,
    })
}

/// Who both rules catch, as one of them names it.
fn shared_sources(a: &Rule<'_>, b: &Rule<'_>, network_of: &BTreeMap<&Mac, &NetworkId>) -> Vec<Who> {
    match (a.all, b.all) {
        (true, true) => return vec![Who::All],
        (true, false) => return b.named(),
        (false, true) => return a.named(),
        (false, false) => {}
    }
    let mut who = BTreeSet::new();
    for (one, other) in [(a, b), (b, a)] {
        who.extend(
            one.named()
                .into_iter()
                .filter(|w| other.catches(w, network_of)),
        );
    }
    who.into_iter().collect()
}

#[derive(Default)]
struct Shared {
    domains: Vec<String>,
    addresses: Vec<String>,
    everything: bool,
}

/// What traffic both rules catch, or `None` when nothing.
fn shared_targets(a: &Rule<'_>, b: &Rule<'_>) -> Option<Shared> {
    use DestinationKind::{Everything, RouterDomains};
    let (da, db) = (a.side.destination, b.side.destination);
    match (da.kind, db.kind) {
        (Everything, Everything) => Some(Shared {
            everything: true,
            ..Shared::default()
        }),
        (Everything, _) => all_of(b),
        (_, Everything) => all_of(a),
        (RouterDomains, RouterDomains) => {
            let domains = shared_domains(&da.domains, &db.domains);
            (!domains.is_empty()).then(|| Shared {
                domains,
                ..Shared::default()
            })
        }
        (RouterDomains, _) => domains_against_addresses(&da.domains, b.side.addresses),
        (_, RouterDomains) => domains_against_addresses(&db.domains, a.side.addresses),
        _ => shared_addresses(a.side.addresses, b.side.addresses),
    }
}

/// All the traffic of `rule`, as it names it.
fn all_of(rule: &Rule<'_>) -> Option<Shared> {
    let d = rule.side.destination;
    let mut shared = Shared::default();
    if matches!(
        d.kind,
        DestinationKind::Domains | DestinationKind::RouterDomains
    ) {
        shared.domains = d.domains.iter().take(SAMPLES).cloned().collect();
    } else {
        shared.addresses = rule
            .side
            .addresses
            .iter()
            .take(SAMPLES)
            .map(|a| a.value.to_string())
            .collect();
    }
    (!shared.domains.is_empty() || !shared.addresses.is_empty()).then_some(shared)
}

fn bare(domain: &str) -> String {
    domain.trim_end_matches('.').to_ascii_lowercase()
}

/// Whether a router domain rule for `rule` catches `name`: itself or a subdomain.
fn domain_catches(rule: &str, name: &str) -> bool {
    let (rule, name) = (bare(rule), bare(name));
    name == rule || name.ends_with(&format!(".{rule}"))
}

fn shared_domains(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = BTreeSet::new();
    for x in a {
        for y in b {
            if domain_catches(x, y) {
                out.insert(bare(y));
            } else if domain_catches(y, x) {
                out.insert(bare(x));
            }
        }
    }
    out.into_iter().take(SAMPLES).collect()
}

/// The domain an address came from, if any.
fn domain_of(entry: &AddressEntry) -> Option<&str> {
    match &entry.origin {
        Origin::Domain(domain)
        | Origin::List {
            domain: Some(domain),
        } => Some(domain),
        _ => None,
    }
}

fn domains_against_addresses(domains: &[String], addresses: &[AddressEntry]) -> Option<Shared> {
    let names: Vec<String> = addresses
        .iter()
        .filter_map(domain_of)
        .map(String::from)
        .collect();
    let domains = shared_domains(domains, &names);
    (!domains.is_empty()).then(|| Shared {
        domains,
        ..Shared::default()
    })
}

/// Addresses held by both, named by their domain where they have one: an
/// address that meets a domain's address is the domain's, not repeated alone.
fn shared_addresses(a: &[AddressEntry], b: &[AddressEntry]) -> Option<Shared> {
    let values =
        |entries: &[AddressEntry]| entries.iter().map(|e| e.value.clone()).collect::<Vec<_>>();
    let mut domains = BTreeSet::new();
    let mut addresses = BTreeSet::new();
    for (i, j) in overlapping_pairs(&values(a), &values(b)) {
        let pair = [&a[i], &b[j]];
        let named: Vec<&str> = pair.iter().filter_map(|e| domain_of(e)).collect();
        if named.is_empty() {
            addresses.extend(pair.iter().map(|e| e.value.to_string()));
        } else {
            domains.extend(named.into_iter().map(bare));
        }
    }
    if domains.is_empty() && addresses.is_empty() {
        return None;
    }
    Some(Shared {
        domains: domains.into_iter().take(SAMPLES).collect(),
        addresses: addresses.into_iter().take(SAMPLES).collect(),
        everything: false,
    })
}

/// The likely winner for every one of `who`, when they agree.
fn forecast(
    a: &Rule<'_>,
    b: &Rule<'_>,
    who: &[Who],
    network_of: &BTreeMap<&Mac, &NetworkId>,
) -> (Option<DestinationId>, Option<Why>) {
    let mut agreed: Option<(DestinationId, Why)> = None;
    for one in who {
        let ranks = |rule: &Rule<'_>| (rule.source_rank(one, network_of), rule.target_rank());
        let (ra, rb) = (ranks(a), ranks(b));
        let (winner, high, low) = match ra.cmp(&rb) {
            std::cmp::Ordering::Greater => (a, ra, rb),
            std::cmp::Ordering::Less => (b, rb, ra),
            std::cmp::Ordering::Equal => return (None, None),
        };
        let why = if high.0 != low.0 {
            match (high.0, low.0) {
                (2, 1) => Why::DeviceOverNetwork,
                (2, _) => Why::DeviceOverAll,
                _ => Why::NetworkOverAll,
            }
        } else {
            match (high.1, low.1) {
                (2, 1) => Why::AddressOverDomain,
                (2, _) => Why::AddressOverEverything,
                _ => Why::DomainOverEverything,
            }
        };
        let id = winner.side.destination.id;
        match agreed {
            None => agreed = Some((id, why)),
            Some((seen, _)) if seen != id => return (None, None),
            Some(_) => {}
        }
    }
    agreed.map_or((None, None), |(id, why)| (Some(id), Some(why)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AddressValue, ExitId, Ports};

    const MAC: &str = "02:00:00:00:00:0a";

    fn groups() -> BTreeMap<GroupId, Group> {
        let lan = Members::some([NetworkId("lan".into())], []).unwrap();
        let mac = Members::some([], [Mac::parse(MAC).unwrap()]).unwrap();
        let guest = Members::some([NetworkId("guest".into())], []).unwrap();
        [
            (1, "Home", lan),
            (2, "Mac", mac),
            (3, "Guests", guest),
            (4, "All", Members::All),
        ]
        .into_iter()
        .map(|(id, name, members)| {
            (
                GroupId(id),
                Group {
                    id: GroupId(id),
                    name: name.into(),
                    members,
                },
            )
        })
        .collect()
    }

    fn clients() -> Vec<RouterClient> {
        vec![RouterClient {
            mac: Mac::parse(MAC).unwrap(),
            name: Some("MacBook".into()),
            ip: None,
            network: Some(NetworkId("lan".into())),
            wired: false,
            online: true,
        }]
    }

    fn destination(id: i64, kind: DestinationKind, group: i64, exit: &str) -> Destination {
        Destination {
            id: DestinationId(id),
            name: format!("D{id}"),
            kind,
            domains: Vec::new(),
            list_url: None,
            ports: Ports::default(),
            resolvers: Vec::new(),
            internal: false,
            read_only: None,
            groups: BTreeSet::from([GroupId(group)]),
            exits: vec![ExitId(exit.into())],
            enabled: true,
            kill_switch: false,
        }
    }

    fn from(domain: &str, address: &str) -> AddressEntry {
        AddressEntry {
            value: AddressValue::parse(address).unwrap(),
            origin: Origin::Domain(domain.into()),
            comment: String::new(),
            first_seen: 0,
            last_confirmed: 0,
            watch_domain: None,
        }
    }

    fn find_in(pairs: &[(Destination, Vec<AddressEntry>)]) -> Vec<Overlap> {
        let sides: Vec<Side<'_>> = pairs
            .iter()
            .map(|(destination, addresses)| Side {
                destination,
                addresses,
            })
            .collect();
        find(&sides, &groups(), &clients())
    }

    fn video() -> Vec<AddressEntry> {
        vec![from("video.example.com", "203.0.113.1")]
    }

    mod journal {
        use super::*;
        use crate::{
            driver::fake::FakeDriver,
            fetch::fake::FakeFetcher,
            store::{Entity, Store},
        };

        type Core = Service<FakeDriver, FakeFetcher>;

        fn state() -> RouterState {
            RouterState {
                networks: Vec::new(),
                clients: clients(),
                exits: Vec::new(),
                rules: Vec::new(),
            }
        }

        /// Applies `d` from group `members` with `addresses`.
        async fn applied(
            core: &Core,
            mut d: Destination,
            members: Members,
            addresses: Vec<AddressEntry>,
        ) -> DestinationId {
            core.store()
                .write(move |repo| {
                    let g = repo.save_group_draft(None, format!("G{}", d.id.0), members)?;
                    repo.promote(Entity::Group(g))?;
                    d.groups = BTreeSet::from([g]);
                    let id = repo.save_destination_draft(None, d, addresses)?;
                    repo.promote(Entity::Destination(id))?;
                    Ok(id)
                })
                .await
                .unwrap()
        }

        async fn overlap_events(core: &Core) -> Vec<crate::model::Event> {
            let events = core.events(None, 100).await.unwrap();
            events
                .into_iter()
                .filter(|e| e.kind == kind::OVERLAP)
                .collect()
        }

        #[tokio::test]
        async fn an_overlap_is_journaled_once_when_it_appears() {
            let core = Service::new(
                FakeDriver::new(state()),
                FakeFetcher::new(),
                Store::open_memory(),
            );
            let lan = Members::some([NetworkId("lan".into())], []).unwrap();
            let mac = Members::some([], [Mac::parse(MAC).unwrap()]).unwrap();
            applied(
                &core,
                destination(1, DestinationKind::Domains, 0, "wg"),
                lan,
                video(),
            )
            .await;
            core.note_overlaps(10, &state()).await;
            core.note_overlaps(20, &state()).await;
            assert_eq!(overlap_events(&core).await, [], "nothing overlaps yet");

            let second = applied(
                &core,
                destination(2, DestinationKind::Domains, 0, "wan"),
                mac,
                video(),
            )
            .await;
            core.note_overlaps(30, &state()).await;
            core.note_overlaps(40, &state()).await;
            let events = overlap_events(&core).await;
            assert_eq!(events.len(), 1, "{events:?}");
            let e = &events[0];
            assert_eq!(e.level, Level::Warn);
            assert_eq!(
                (e.params["name"].as_str(), e.params["other"].as_str()),
                ("D1", "D2")
            );
            assert_eq!(e.params["winner"], "D2");
            assert_eq!(e.params["variant"], "forecast");
            assert_eq!(e.params["why"], "device_over_network");

            // Gone, then back: news again.
            for (enabled, at) in [(false, 50), (true, 60)] {
                let mut d = destination(2, DestinationKind::Domains, 0, "wan");
                core.store()
                    .write(move |repo| {
                        d.id = second;
                        d.groups = repo
                            .destinations()?
                            .into_iter()
                            .find_map(|s| s.applied.filter(|a| a.id == second))
                            .map(|a| a.groups)
                            .unwrap_or_default();
                        d.enabled = enabled;
                        repo.save_destination_draft(Some(second), d, video())?;
                        repo.promote(Entity::Destination(second))
                    })
                    .await
                    .unwrap();
                core.note_overlaps(at, &state()).await;
            }
            assert_eq!(overlap_events(&core).await.len(), 2);
        }

        #[tokio::test]
        async fn overlaps_seen_at_start_are_not_journaled() {
            let core = Service::new(
                FakeDriver::new(state()),
                FakeFetcher::new(),
                Store::open_memory(),
            );
            let lan = || Members::some([NetworkId("lan".into())], []).unwrap();
            applied(
                &core,
                destination(1, DestinationKind::Domains, 0, "wg"),
                lan(),
                video(),
            )
            .await;
            applied(
                &core,
                destination(2, DestinationKind::Domains, 0, "wan"),
                lan(),
                video(),
            )
            .await;
            core.note_overlaps(10, &state()).await;
            core.note_overlaps(20, &state()).await;
            assert_eq!(overlap_events(&core).await, []);
        }
    }

    #[test]
    fn device_rule_is_forecast_over_its_network_rule() {
        let overlaps = find_in(&[
            (destination(1, DestinationKind::Domains, 1, "wg"), video()),
            (destination(2, DestinationKind::Domains, 2, "wan"), video()),
        ]);
        assert_eq!(overlaps.len(), 1);
        let o = &overlaps[0];
        assert_eq!((o.a, o.b), (DestinationId(1), DestinationId(2)));
        assert_eq!(o.who, [Who::Device(Mac::parse(MAC).unwrap())]);
        assert_eq!(o.domains, ["video.example.com"]);
        assert!(o.addresses.is_empty());
        assert_eq!(o.winner, Some(DestinationId(2)));
        assert_eq!(o.why, Some(Why::DeviceOverNetwork));
    }

    #[test]
    fn equal_rules_get_no_forecast() {
        let overlaps = find_in(&[
            (destination(1, DestinationKind::Domains, 1, "wg"), video()),
            (destination(2, DestinationKind::Domains, 1, "wan"), video()),
        ]);
        assert_eq!(overlaps[0].who, [Who::Network(NetworkId("lan".into()))]);
        assert_eq!((overlaps[0].winner, overlaps[0].why), (None, None));
    }

    #[test]
    fn same_exits_other_people_other_addresses_or_ports_do_not_overlap() {
        let other = vec![from("other.example.com", "198.51.100.1")];
        let mut ports = destination(2, DestinationKind::Domains, 2, "wan");
        ports.ports = Ports::parse("443").unwrap();
        let mut web = destination(1, DestinationKind::Domains, 1, "wg");
        web.ports = Ports::parse("80").unwrap();
        for pairs in [
            [
                (destination(1, DestinationKind::Domains, 1, "wg"), video()),
                (destination(2, DestinationKind::Domains, 2, "wg"), video()),
            ],
            [
                (destination(1, DestinationKind::Domains, 1, "wg"), video()),
                (destination(2, DestinationKind::Domains, 3, "wan"), video()),
            ],
            [
                (destination(1, DestinationKind::Domains, 1, "wg"), video()),
                (
                    destination(2, DestinationKind::Domains, 2, "wan"),
                    other.clone(),
                ),
            ],
            [(web, video()), (ports, video())],
        ] {
            assert_eq!(find_in(&pairs), []);
        }
    }

    #[test]
    fn all_traffic_loses_to_a_named_target_for_the_same_people() {
        let mut domains = destination(2, DestinationKind::Domains, 1, "wan");
        domains.domains = vec!["video.example.com".into()];
        let overlaps = find_in(&[
            (
                destination(1, DestinationKind::Everything, 1, "wg"),
                Vec::new(),
            ),
            (domains, video()),
        ]);
        assert_eq!(overlaps[0].domains, ["video.example.com"]);
        assert_eq!(overlaps[0].winner, Some(DestinationId(2)));
        assert_eq!(overlaps[0].why, Some(Why::AddressOverEverything));
    }

    #[test]
    fn router_domain_catches_its_subdomains_and_loses_to_addresses() {
        let mut router = destination(1, DestinationKind::RouterDomains, 1, "wg");
        router.domains = vec!["Example.com.".into()];
        let overlaps = find_in(&[
            (router, Vec::new()),
            (destination(2, DestinationKind::Domains, 1, "wan"), video()),
        ]);
        assert_eq!(overlaps[0].domains, ["video.example.com"]);
        assert_eq!(overlaps[0].why, Some(Why::AddressOverDomain));
    }

    #[test]
    fn all_devices_meet_the_other_rules_sources() {
        let overlaps = find_in(&[
            (
                destination(1, DestinationKind::Addresses, 4, "wg"),
                vec![AddressEntry {
                    origin: Origin::Manual,
                    ..from("x", "203.0.113.0/24")
                }],
            ),
            (destination(2, DestinationKind::Domains, 3, "wan"), video()),
        ]);
        assert_eq!(overlaps[0].who, [Who::Network(NetworkId("guest".into()))]);
        // The domain names the shared address; the subnet around it is not repeated.
        assert_eq!(overlaps[0].domains, ["video.example.com"]);
        assert!(overlaps[0].addresses.is_empty());
        assert_eq!(overlaps[0].why, Some(Why::NetworkOverAll));
    }
}
