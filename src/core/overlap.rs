//! Destinations whose rules catch the same traffic and send it to different
//! exits. UniFi does not document which of two such rules wins, so each
//! overlap carries a forecast by how gateways behave in practice: a rule for a
//! device before one for its network, a network before all devices, then an
//! address before a domain before all traffic. Equal rules get no forecast.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    ops::ControlFlow,
};

use serde::Serialize;

use super::{
    Service,
    events::{self, kind},
    plan::{DestinationEntry, EffectiveModel, desired_exit, hand_edit},
};
use crate::{
    driver::{RouterClient, RouterDriver, RouterRule, RouterState, RuleTarget},
    fetch::Fetcher,
    model::{
        AddressEntry, AddressValue, Destination, DestinationId, DestinationKind, ExitId, Group,
        GroupId, Level, Mac, Members, NetworkId, Origin, Resolution, Timestamp, overlapping_pairs,
        shared,
    },
};

/// How many shared domains or addresses an overlap names.
const SAMPLES: usize = 10;

/// One destination as its router rule catches traffic.
pub struct Side<'a> {
    pub destination: Cow<'a, Destination>,
    /// Who the rule catches: the members of each of its groups.
    pub sources: Vec<&'a Members>,
    /// What the rule holds: the typed addresses, and a tracked list's
    /// resolved ones.
    pub addresses: Vec<Cow<'a, AddressEntry>>,
    /// The one exit of the list the rule sends its traffic to.
    pub exit: ExitId,
}

impl<'a> Side<'a> {
    /// `destination` as a rule from `sources` of `manual` addresses and, for
    /// a tracked list, the `resolved` version, sent to `exit`.
    fn of(
        destination: Cow<'a, Destination>,
        sources: Vec<&'a Members>,
        manual: &'a [AddressEntry],
        resolved: Option<&'a Resolution>,
        exit: Option<ExitId>,
    ) -> Option<Side<'a>> {
        let tracked = match destination.kind {
            DestinationKind::Domains | DestinationKind::List => resolved,
            _ => None,
        };
        let addresses = match destination.kind {
            DestinationKind::Everything | DestinationKind::RouterDomains => Vec::new(),
            _ => manual
                .iter()
                .chain(tracked.into_iter().flat_map(|r| &r.entries))
                .map(Cow::Borrowed)
                .collect(),
        };
        Some(Side {
            destination,
            sources,
            addresses,
            exit: exit?,
        })
    }
}

/// The members of the groups of `destination`, of those in `groups`.
fn members_of<'a>(
    destination: &Destination,
    groups: &'a BTreeMap<GroupId, Group>,
) -> Vec<&'a Members> {
    destination
        .groups
        .iter()
        .filter_map(|id| Some(&groups.get(id)?.members))
        .collect()
}

fn live_rule<'a>(state: &'a RouterState, entry: &DestinationEntry) -> Option<&'a RouterRule> {
    let id = entry.rule_id.as_ref()?;
    state.rules.iter().find(|r| r.id.as_ref() == Some(id))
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
    /// The same rule wins for each of the people, by more than one of the
    /// reasons above.
    Mixed,
    /// Without a winner: each rule wins for some of the people.
    Split,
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
            Why::Mixed => "mixed",
            Why::Split => "split",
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
    /// The rule that likely wins; `None` when the router decides.
    pub winner: Option<DestinationId>,
    /// The exit the winner's rule sends the traffic to, as forecast.
    pub winner_exit: Option<ExitId>,
    /// Why the winner wins, or why there is none: `Split`, or `None` when
    /// the rules are equally specific for someone.
    pub why: Option<Why>,
}

/// The overlaps once the drafts are applied, as the plan would write the
/// rules: what the map and the plan show.
pub fn of_effective(model: &EffectiveModel, state: &RouterState) -> Vec<Overlap> {
    let groups: BTreeMap<GroupId, Group> = model
        .groups
        .iter()
        .filter_map(|(id, s)| Some((*id, s.effective()?.clone())))
        .collect();
    let sides: Vec<Side<'_>> = model
        .destinations
        .values()
        .filter_map(|entry| {
            let destination = entry.stored.effective()?;
            let live = live_rule(state, entry);
            let tracked = matches!(
                destination.kind,
                DestinationKind::Domains | DestinationKind::List
            );
            // A new tracked rule is written with its first Current version,
            // as the plan does; until then it catches nothing.
            if tracked && entry.resolved.is_none() && live.is_none() {
                return None;
            }
            // Apply leaves a hand-edited rule alone until the user's choice:
            // the router's rule stands, whatever the draft.
            if let Some(live) = live.filter(|live| hand_edit(entry, live).is_some()) {
                return live_side(entry, live);
            }
            let exit = desired_exit(destination, live, state);
            let sources = members_of(destination, &groups);
            let (addresses, resolved) = (&entry.addresses, entry.resolved.as_ref());
            Side::of(
                Cow::Borrowed(destination),
                sources,
                addresses,
                resolved,
                exit,
            )
        })
        .collect();
    find(&sides, &state.clients)
}

/// The overlaps of the rules on the router: each as the router has it, with
/// the addresses it holds named as the version it was written with names
/// them. A rule the router lacks catches nothing.
pub fn of_applied(model: &EffectiveModel, state: &RouterState) -> Vec<Overlap> {
    let sides: Vec<Side<'_>> = model
        .destinations
        .values()
        .filter_map(|entry| live_side(entry, live_rule(state, entry)?))
        .collect();
    find(&sides, &state.clients)
}

/// The side of `entry` as the router has its rule `live`: the addresses it
/// holds named as the version it was written with names them.
fn live_side<'a>(entry: &'a DestinationEntry, live: &'a RouterRule) -> Option<Side<'a>> {
    let applied = entry.stored.applied.as_ref()?;
    let mut destination = applied.clone();
    destination.enabled = live.enabled;
    match &live.target {
        RuleTarget::Addresses { ports, .. } => {
            if !matches!(
                destination.kind,
                DestinationKind::Domains | DestinationKind::List
            ) {
                destination.kind = DestinationKind::Addresses;
            }
            destination.ports = ports.clone();
        }
        RuleTarget::RouterDomains { domains, ports } => {
            destination.kind = DestinationKind::RouterDomains;
            destination.domains = domains.clone();
            destination.ports = ports.clone();
        }
        RuleTarget::Everything => destination.kind = DestinationKind::Everything,
        // What such a rule catches is not known.
        RuleTarget::Unsupported { .. } => return None,
    }
    let (addresses, synced) = (&entry.applied_addresses, entry.synced.as_ref());
    let exit = Some(live.exit.clone());
    let mut side = Side::of(
        Cow::Owned(destination),
        vec![&live.sources],
        addresses,
        synced,
        exit,
    )?;
    // The router's list counts, a hand edit included; what is stored
    // only names its addresses.
    if let RuleTarget::Addresses { values, .. } = &live.target {
        side.addresses = held(values, &side.addresses);
    }
    Some(side)
}

/// `values` as entries: the known one of each, else a bare address.
fn held<'a>(
    values: &[AddressValue],
    known: &[Cow<'a, AddressEntry>],
) -> Vec<Cow<'a, AddressEntry>> {
    values
        .iter()
        .map(|value| {
            known
                .iter()
                .find(|e| e.value == *value)
                .cloned()
                .unwrap_or_else(|| {
                    Cow::Owned(AddressEntry {
                        value: value.clone(),
                        origin: Origin::Imported,
                        comment: String::new(),
                        first_seen: 0,
                        last_confirmed: 0,
                        watch_domain: None,
                    })
                })
        })
        .collect()
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    /// Journals each overlap of the applied destinations once, when it
    /// appears: after an apply or when refreshed addresses meet another
    /// rule's. One that goes away is news again if it comes back. The first
    /// look after start only sets the baseline.
    pub async fn note_overlaps(&self, now: Timestamp, state: &RouterState) {
        // A write since `state` was read, a failover switch say, may have
        // moved a rule's exit: the next look judges, against the same baseline.
        // The lock keeps a write from finishing until the overlaps are noted.
        let read_at = self.watch().read_at_write;
        let guard = self.lock_write().await;
        if self.write_count() != read_at {
            guard.release_unwritten();
            return;
        }
        let model = match self.store.read(EffectiveModel::load).await {
            Ok(model) => model,
            Err(error) => {
                eprintln!("overlaps: {error}");
                guard.release_unwritten();
                return;
            }
        };
        let overlaps = of_applied(&model, state);
        let news: Vec<&Overlap> = {
            let mut watch = self.watch();
            let news: Vec<&Overlap> = match &watch.overlaps {
                Some(known) => overlaps
                    .iter()
                    .filter(|o| !known.contains(&(o.a, o.b)))
                    .collect(),
                None => Vec::new(),
            };
            // A news overlap counts as seen once its journal line is written.
            let seen = overlaps
                .iter()
                .filter(|o| !news.contains(o))
                .map(|o| (o.a, o.b));
            watch.overlaps = Some(seen.collect());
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
            if self
                .record(now, Level::Warn, kind::OVERLAP, &object, params, text)
                .await
            {
                let mut watch = self.watch();
                watch.overlaps.get_or_insert_default().insert((o.a, o.b));
            }
        }
        guard.release_unwritten();
    }
}

/// Every pair of `sides` that overlaps, `a` before `b` by id.
pub fn find(sides: &[Side<'_>], clients: &[RouterClient]) -> Vec<Overlap> {
    let network_of: BTreeMap<&Mac, &NetworkId> = clients
        .iter()
        .filter_map(|c| Some((&c.mac, c.network.as_ref()?)))
        .collect();
    let mut rules: Vec<Rule<'_>> = sides
        .iter()
        .filter(|side| {
            let d = &side.destination;
            d.enabled && !side.sources.is_empty() && !d.exits.is_empty()
        })
        .map(Rule::new)
        .collect();
    rules.sort_by_key(|rule| rule.side.destination.id);
    let mut out = Vec::new();
    for (i, a) in rules.iter().enumerate() {
        for b in &rules[i + 1..] {
            if let Some(overlap) = a.overlap(b, &network_of) {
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
    fn new(side: &'a Side<'a>) -> Rule<'a> {
        let mut rule = Rule {
            side,
            all: false,
            networks: BTreeSet::new(),
            devices: BTreeSet::new(),
        };
        for members in &side.sources {
            match members {
                Members::All => rule.all = true,
                Members::Some { networks, devices } => {
                    rule.networks.extend(networks);
                    rule.devices.extend(devices);
                }
            }
        }
        // As the planner writes it: all devices, named ones aside.
        if rule.all {
            rule.networks.clear();
            rule.devices.clear();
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

impl Rule<'_> {
    /// How the rule and `b` overlap, if they do: both catch some of the same
    /// traffic and send it to different exits.
    fn overlap(&self, b: &Rule<'_>, network_of: &BTreeMap<&Mac, &NetworkId>) -> Option<Overlap> {
        let a = self;
        let (da, db) = (&*a.side.destination, &*b.side.destination);
        // A rule of all traffic is written without ports: it holds every port.
        let everything = |d: &Destination| d.kind == DestinationKind::Everything;
        let ports_meet = everything(da) || everything(db) || da.ports.overlaps(&db.ports);
        if a.side.exit == b.side.exit || !ports_meet {
            return None;
        }
        let who = shared_sources(a, b, network_of);
        if who.is_empty() {
            return None;
        }
        let what = a.shared_targets(b)?;
        let (winner, why) = forecast(a, b, &who, network_of);
        let side_of = |id: DestinationId| if id == da.id { a.side } else { b.side };
        let winner_exit = winner.map(|id| side_of(id).exit.clone());
        Some(Overlap {
            a: da.id,
            b: db.id,
            who,
            domains: what.domains,
            addresses: what.addresses,
            everything: what.everything,
            winner,
            winner_exit,
            why,
        })
    }

    /// What traffic the rule and `b` both catch, or `None` when nothing.
    fn shared_targets(&self, b: &Rule<'_>) -> Option<Shared> {
        let a = self;
        use DestinationKind::{Everything, RouterDomains};
        let (da, db) = (&*a.side.destination, &*b.side.destination);
        match (da.kind, db.kind) {
            (Everything, Everything) => Some(Shared {
                everything: true,
                ..Shared::default()
            }),
            (Everything, _) => b.all_traffic(),
            (_, Everything) => a.all_traffic(),
            (RouterDomains, RouterDomains) => {
                let domains = shared_domains(&da.domains, &db.domains);
                (!domains.is_empty()).then(|| Shared {
                    domains,
                    ..Shared::default()
                })
            }
            (RouterDomains, _) => domains_against_addresses(&da.domains, &b.side.addresses),
            (_, RouterDomains) => domains_against_addresses(&db.domains, &a.side.addresses),
            _ => shared_addresses(&a.side.addresses, &b.side.addresses),
        }
    }

    /// All the traffic of the rule, as it names it: the domains of a router domain
    /// rule, else the addresses it holds, by their domain where they have one.
    fn all_traffic(&self) -> Option<Shared> {
        let d = &*self.side.destination;
        let mut shared = Shared::default();
        if d.kind == DestinationKind::RouterDomains {
            shared.domains = d.domains.iter().take(SAMPLES).cloned().collect();
        } else {
            let (mut domains, mut addresses) = (BTreeSet::new(), BTreeSet::new());
            for entry in &self.side.addresses {
                match domain_of(entry) {
                    Some(domain) => sample(&mut domains, bare(domain)),
                    None => sample(&mut addresses, entry.value.to_string()),
                }
            }
            shared.domains = domains.into_iter().collect();
            shared.addresses = addresses.into_iter().collect();
        }
        (!shared.domains.is_empty() || !shared.addresses.is_empty()).then_some(shared)
    }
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

/// Adds `item` while `set` holds fewer than `SAMPLES`.
fn sample(set: &mut BTreeSet<String>, item: String) {
    if set.len() < SAMPLES {
        set.insert(item);
    }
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

fn domains_against_addresses(
    domains: &[String],
    addresses: &[Cow<'_, AddressEntry>],
) -> Option<Shared> {
    let names: Vec<String> = addresses
        .iter()
        .filter_map(|e| domain_of(e))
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
fn shared_addresses(a: &[Cow<'_, AddressEntry>], b: &[Cow<'_, AddressEntry>]) -> Option<Shared> {
    let values = |entries: &[Cow<'_, AddressEntry>]| {
        entries.iter().map(|e| e.value.clone()).collect::<Vec<_>>()
    };
    let mut domains = BTreeSet::new();
    let mut addresses = BTreeSet::new();
    let mut met = false;
    overlapping_pairs(&values(a), &values(b), |i, j| {
        met = true;
        let pair = [&*a[i], &*b[j]];
        let named: Vec<&str> = pair.iter().filter_map(|e| domain_of(e)).collect();
        if named.is_empty() {
            if let Some(common) = shared(&pair[0].value, &pair[1].value) {
                sample(&mut addresses, common.to_string());
            }
        } else {
            for domain in named {
                sample(&mut domains, bare(domain));
            }
        }
        // Both kinds of sample are full: the rest only repeats them.
        if domains.len() < SAMPLES || addresses.len() < SAMPLES {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    });
    met.then(|| Shared {
        domains: domains.into_iter().collect(),
        addresses: addresses.into_iter().collect(),
        everything: false,
    })
}

/// The likely winner for every one of `who`, when they agree, and why.
fn forecast(
    a: &Rule<'_>,
    b: &Rule<'_>,
    who: &[Who],
    network_of: &BTreeMap<&Mac, &NetworkId>,
) -> (Option<DestinationId>, Option<Why>) {
    let mut picks = Vec::new();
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
        picks.push((winner.side.destination.id, why));
    }
    let Some(&(id, why)) = picks.first() else {
        return (None, None);
    };
    if picks.iter().any(|&(other, _)| other != id) {
        return (None, Some(Why::Split));
    }
    let mixed = picks.iter().any(|&(_, other)| other != why);
    (Some(id), Some(if mixed { Why::Mixed } else { why }))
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
        let groups = groups();
        let sides: Vec<Side<'_>> = pairs
            .iter()
            .map(|(destination, addresses)| Side {
                destination: Cow::Borrowed(destination),
                sources: members_of(destination, &groups),
                addresses: addresses.iter().map(Cow::Borrowed).collect(),
                exit: destination.exits[0].clone(),
            })
            .collect();
        find(&sides, &clients())
    }

    fn video() -> Vec<AddressEntry> {
        vec![from("video.example.com", "203.0.113.1")]
    }

    mod journal {
        use super::*;
        use crate::{
            driver::{RouterDriver, fake::FakeDriver},
            fetch::fake::FakeFetcher,
            model::RuleId,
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

        /// Applies `d` from group `members` with `addresses`, and puts its
        /// rule on the router. Returns the destination and its rule.
        async fn applied(
            core: &Core,
            mut d: Destination,
            members: Members,
            addresses: Vec<AddressEntry>,
        ) -> (DestinationId, RuleId) {
            let rule = RouterRule {
                id: None,
                name: d.name.clone(),
                enabled: d.enabled,
                kill_switch: false,
                sources: members.clone(),
                target: RuleTarget::Addresses {
                    values: addresses.iter().map(|e| e.value.clone()).collect(),
                    ports: Ports::default(),
                },
                exit: d.exits[0].clone(),
                revision: String::new(),
            };
            let rule_id = core.driver().create_rule(&rule).await.unwrap();
            let linked = rule_id.clone();
            let id = core
                .store()
                .write(move |repo| {
                    let g = repo.save_group_draft(None, format!("G{}", d.id.0), members)?;
                    repo.promote(Entity::Group(g))?;
                    d.groups = BTreeSet::from([g]);
                    let id = repo.save_destination_draft(None, d, addresses)?;
                    repo.promote(Entity::Destination(id))?;
                    repo.set_destination_rule(id, Some(&linked))?;
                    Ok(id)
                })
                .await
                .unwrap();
            (id, rule_id)
        }

        /// One look at the router, as the watch takes it.
        async fn look(core: &Core, now: Timestamp) {
            let state = core.observe(now).await.unwrap();
            core.note_overlaps(now, &state).await;
        }

        async fn overlap_events(core: &Core) -> Vec<crate::model::Event> {
            let events = core.events(None, 100).await.unwrap();
            events
                .into_iter()
                .filter(|e| e.kind == kind::OVERLAP)
                .collect()
        }

        #[tokio::test]
        async fn a_look_a_write_overtook_journals_no_overlap() {
            let core = Service::new(
                FakeDriver::new(state()),
                FakeFetcher::new(),
                Store::open_memory(),
            );
            let lan = Members::some([NetworkId("lan".into())], []).unwrap();
            let mac = Members::some([], [Mac::parse(MAC).unwrap()]).unwrap();
            let first = destination(1, DestinationKind::Domains, 0, "wg");
            applied(&core, first, lan, video()).await;
            let seen = core.observe(10).await.unwrap();
            core.note_overlaps(10, &seen).await;
            let second = destination(2, DestinationKind::Domains, 0, "wan");
            applied(&core, second, mac, video()).await;
            let stale = core.observe(20).await.unwrap();
            // A failover switch, say, between the read and the overlaps.
            drop(core.lock_write().await);

            core.note_overlaps(20, &stale).await;

            assert_eq!(overlap_events(&core).await, []);
            let fresh = core.observe(30).await.unwrap();
            core.note_overlaps(30, &fresh).await;
            assert_eq!(overlap_events(&core).await.len(), 1, "still news");
        }

        #[tokio::test]
        async fn a_write_that_ends_while_the_overlaps_are_read_journals_none() {
            let core = Service::new(
                FakeDriver::new(state()),
                FakeFetcher::new(),
                Store::open_memory(),
            );
            let lan = Members::some([NetworkId("lan".into())], []).unwrap();
            let mac = Members::some([], [Mac::parse(MAC).unwrap()]).unwrap();
            let first = destination(1, DestinationKind::Domains, 0, "wg");
            applied(&core, first, lan, video()).await;
            let seen = core.observe(10).await.unwrap();
            core.note_overlaps(10, &seen).await;
            let second = destination(2, DestinationKind::Domains, 0, "wan");
            applied(&core, second, mac, video()).await;
            let stale = core.observe(20).await.unwrap();
            // A failover switch, say, under way as the overlaps are noted.
            let switch = async {
                let guard = core.lock_write().await;
                tokio::task::yield_now().await;
                drop(guard);
            };

            tokio::join!(switch, core.note_overlaps(20, &stale));

            assert_eq!(overlap_events(&core).await, []);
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
            look(&core, 10).await;
            look(&core, 20).await;
            assert_eq!(overlap_events(&core).await, [], "nothing overlaps yet");

            let (_, second) = applied(
                &core,
                destination(2, DestinationKind::Domains, 0, "wan"),
                mac,
                video(),
            )
            .await;
            look(&core, 30).await;
            look(&core, 40).await;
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
                core.driver()
                    .external_edit(&second, |r| r.enabled = enabled);
                look(&core, at).await;
            }
            assert_eq!(overlap_events(&core).await.len(), 2);
        }

        #[tokio::test]
        async fn an_overlap_whose_line_was_not_written_is_told_later() {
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
            look(&core, 10).await;
            applied(
                &core,
                destination(2, DestinationKind::Domains, 0, "wan"),
                lan(),
                video(),
            )
            .await;
            let journal = |fail| core.store().write(move |repo| repo.fail_journal(fail));

            journal(true).await.unwrap();
            look(&core, 20).await;
            journal(false).await.unwrap();
            assert_eq!(overlap_events(&core).await, []);

            look(&core, 30).await;
            look(&core, 40).await;
            assert_eq!(overlap_events(&core).await.len(), 1);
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
            look(&core, 10).await;
            look(&core, 20).await;
            assert_eq!(overlap_events(&core).await, []);
        }
    }

    mod model {
        use super::*;
        use crate::{
            driver::RuleTarget,
            model::{ResolutionId, ResolutionStatus, RuleId},
            store::Stored,
        };

        /// `d` applied as tracked by `resolved`, linked to rule `rule`.
        fn entry(d: Destination, resolved: &[&str], rule: Option<&str>) -> DestinationEntry {
            let resolution = Resolution {
                id: ResolutionId(d.id.0),
                destination: d.id,
                config_hash: String::new(),
                created_at: 0,
                status: ResolutionStatus::Current,
                entries: resolved
                    .iter()
                    .map(|a| from("video.example.com", a))
                    .collect(),
                dropped: Vec::new(),
            };
            DestinationEntry {
                stored: Stored {
                    applied: Some(d),
                    draft: None,
                },
                addresses: Vec::new(),
                applied_addresses: Vec::new(),
                resolved: Some(resolution.clone()),
                applied_resolved: Some(resolution.clone()),
                rule_id: rule.map(|r| RuleId(r.into())),
                synced: Some(resolution),
                active_exit: None,
            }
        }

        fn model_of(entries: Vec<DestinationEntry>) -> EffectiveModel {
            EffectiveModel {
                groups: groups()
                    .into_iter()
                    .map(|(id, g)| {
                        let stored = Stored {
                            applied: Some(g),
                            draft: None,
                        };
                        (id, stored)
                    })
                    .collect(),
                destinations: entries
                    .into_iter()
                    .map(|e| (e.stored.applied.as_ref().unwrap().id, e))
                    .collect(),
            }
        }

        fn live(id: &str, exit: &str) -> RouterRule {
            RouterRule {
                id: Some(RuleId(id.into())),
                name: id.into(),
                enabled: true,
                kill_switch: false,
                sources: Members::All,
                target: RuleTarget::Everything,
                exit: ExitId(exit.into()),
                revision: String::new(),
            }
        }

        fn state(rules: Vec<RouterRule>) -> RouterState {
            RouterState {
                networks: Vec::new(),
                clients: clients(),
                exits: Vec::new(),
                rules,
            }
        }

        /// Rule `id` on `exit` from `sources`, holding `address`.
        fn holding(id: &str, exit: &str, sources: Members, address: &str) -> RouterRule {
            RouterRule {
                sources,
                target: RuleTarget::Addresses {
                    values: vec![AddressValue::parse(address).unwrap()],
                    ports: Ports::default(),
                },
                ..live(id, exit)
            }
        }

        fn lan() -> Members {
            Members::some([NetworkId("lan".into())], []).unwrap()
        }

        fn mac() -> Members {
            Members::some([], [Mac::parse(MAC).unwrap()]).unwrap()
        }

        /// Two tracked destinations on other exits, one for the LAN and one
        /// for its MacBook, of one resolved address, linked to r1 and r2.
        fn tracked_pair() -> EffectiveModel {
            model_of(vec![
                entry(
                    destination(1, DestinationKind::Domains, 1, "wg"),
                    &["203.0.113.1"],
                    Some("r1"),
                ),
                entry(
                    destination(2, DestinationKind::Domains, 2, "wan"),
                    &["203.0.113.1"],
                    Some("r2"),
                ),
            ])
        }

        #[test]
        fn tracked_lists_meet_by_their_resolved_addresses() {
            let model = tracked_pair();
            let on_router = state(vec![
                holding("r1", "wg", lan(), "203.0.113.1"),
                holding("r2", "wan", mac(), "203.0.113.1"),
            ]);
            for overlaps in [
                of_effective(&model, &state(Vec::new())),
                of_applied(&model, &on_router),
            ] {
                assert_eq!(overlaps.len(), 1);
                assert_eq!(overlaps[0].domains, ["video.example.com"]);
            }
        }

        #[test]
        fn the_preview_keeps_a_hand_edited_list_until_the_choice() {
            let mut tracked = destination(1, DestinationKind::Domains, 1, "wg");
            tracked.domains = vec!["video.example.com".into()];
            let mut edited = entry(tracked, &["203.0.113.5"], Some("r1"));
            let applied = edited.stored.applied.as_ref().unwrap();
            let hash = crate::core::source::SourceConfig::of(applied)
                .unwrap()
                .hash();
            for version in [&mut edited.synced, &mut edited.applied_resolved] {
                version.as_mut().unwrap().config_hash = hash.clone();
            }
            let model = model_of(vec![
                edited,
                entry(
                    destination(2, DestinationKind::Domains, 2, "wan"),
                    &["203.0.113.1"],
                    Some("r2"),
                ),
            ]);
            // r1's list was edited by hand to the address r2 holds.
            let on_router = state(vec![
                holding("r1", "wg", lan(), "203.0.113.1"),
                holding("r2", "wan", mac(), "203.0.113.1"),
            ]);
            assert_eq!(of_effective(&model, &on_router).len(), 1);
        }

        #[test]
        fn the_preview_keeps_a_hand_edited_rule_whatever_the_draft() {
            let mut tracked = destination(1, DestinationKind::Domains, 1, "wg");
            tracked.domains = vec!["video.example.com".into()];
            let mut edited = entry(tracked.clone(), &["203.0.113.5"], Some("r1"));
            let hash = crate::core::source::SourceConfig::of(&tracked)
                .unwrap()
                .hash();
            for version in [&mut edited.synced, &mut edited.applied_resolved] {
                version.as_mut().unwrap().config_hash = hash.clone();
            }
            // The draft would catch all traffic, but Apply waits for the choice.
            edited.stored.draft = Some(crate::store::Draft::Upsert(Destination {
                kind: DestinationKind::Everything,
                ..tracked
            }));
            let model = model_of(vec![
                edited,
                entry(
                    destination(2, DestinationKind::Domains, 2, "wan"),
                    &["203.0.113.2"],
                    Some("r2"),
                ),
            ]);
            let on_router = state(vec![
                holding("r1", "wg", lan(), "203.0.113.1"),
                holding("r2", "wan", mac(), "203.0.113.2"),
            ]);
            assert_eq!(of_effective(&model, &on_router), []);
        }

        #[test]
        fn the_journal_takes_each_rule_as_the_router_has_it() {
            let model = tracked_pair();
            let r1 = || holding("r1", "wg", lan(), "203.0.113.1");
            let r2 = || holding("r2", "wan", mac(), "203.0.113.1");
            let off = RouterRule {
                enabled: false,
                ..r1()
            };
            let other_port = RouterRule {
                target: RuleTarget::Addresses {
                    values: vec![AddressValue::parse("203.0.113.1").unwrap()],
                    ports: Ports::parse("8443").unwrap(),
                },
                ..r1()
            };
            let r2_on_443 = RouterRule {
                target: RuleTarget::Addresses {
                    values: vec![AddressValue::parse("203.0.113.1").unwrap()],
                    ports: Ports::parse("443").unwrap(),
                },
                ..r2()
            };
            let guests = holding(
                "r1",
                "wg",
                Members::some([NetworkId("guest".into())], []).unwrap(),
                "203.0.113.1",
            );
            for (rules, why) in [
                (vec![r2()], "the first rule is gone from the router"),
                (vec![off, r2()], "the first rule is off on the router"),
                (vec![other_port, r2_on_443], "the router's ports differ"),
                (vec![guests, r2()], "the router's sources differ"),
            ] {
                assert_eq!(of_applied(&model, &state(rules)), [], "{why}");
            }
        }

        #[test]
        fn a_new_tracked_rule_catches_nothing_before_its_first_version() {
            let mut waiting = entry(
                destination(2, DestinationKind::Domains, 2, "wan"),
                &[],
                None,
            );
            waiting.resolved = None;
            waiting.addresses = vec![AddressEntry {
                value: AddressValue::parse("203.0.113.1").unwrap(),
                origin: Origin::Manual,
                comment: String::new(),
                first_seen: 0,
                last_confirmed: 0,
                watch_domain: None,
            }];
            let model = model_of(vec![
                entry(
                    destination(1, DestinationKind::Domains, 1, "wg"),
                    &["203.0.113.1"],
                    None,
                ),
                waiting,
            ]);

            assert_eq!(of_effective(&model, &state(Vec::new())), []);
        }

        #[test]
        fn the_journal_judges_a_hand_edited_rule_by_the_routers_list() {
            let model = tracked_pair();
            // The first rule's address was changed on the router by hand.
            let edited = state(vec![
                holding("r1", "wg", lan(), "203.0.113.2"),
                holding("r2", "wan", mac(), "203.0.113.1"),
            ]);
            assert_eq!(of_applied(&model, &edited), []);
            let both = state(vec![
                holding("r1", "wg", lan(), "203.0.113.1"),
                holding("r2", "wan", mac(), "203.0.113.1"),
            ]);
            let overlaps = of_applied(&model, &both);
            assert_eq!(
                overlaps[0].domains,
                ["video.example.com"],
                "named by what is stored"
            );
        }

        #[test]
        fn the_exits_compared_are_the_ones_the_rules_send_to() {
            let failover = |id| {
                let mut d = destination(id, DestinationKind::Domains, 1, "wg");
                d.exits = vec![ExitId("wg".into()), ExitId("wan".into())];
                d
            };
            let model = model_of(vec![
                entry(failover(1), &["203.0.113.1"], Some("r1")),
                entry(failover(2), &["203.0.113.1"], Some("r2")),
            ]);
            let apart = state(vec![live("r1", "wg"), live("r2", "wan")]);
            assert_eq!(
                of_applied(&model, &apart).len(),
                1,
                "same lists, other exits"
            );
            let together = state(vec![live("r1", "wg"), live("r2", "wg")]);
            assert_eq!(of_applied(&model, &together), []);
        }
    }

    #[test]
    fn other_failover_lists_on_one_exit_do_not_overlap() {
        let mut failover = destination(1, DestinationKind::Domains, 1, "wg");
        failover.exits.push(ExitId("wan".into()));
        let overlaps = find_in(&[
            (failover, video()),
            (destination(2, DestinationKind::Domains, 2, "wg"), video()),
        ]);
        assert_eq!(overlaps, []);
    }

    #[test]
    fn all_traffic_meets_every_port() {
        let mut everything = destination(1, DestinationKind::Everything, 1, "wg");
        everything.ports = Ports::parse("80").unwrap();
        let mut web = destination(2, DestinationKind::Domains, 1, "wan");
        web.ports = Ports::parse("443").unwrap();
        let overlaps = find_in(&[(everything, Vec::new()), (web, video())]);
        assert_eq!(overlaps.len(), 1);
    }

    #[test]
    fn all_devices_with_a_named_device_rank_as_all_devices() {
        let mut both = destination(1, DestinationKind::Domains, 4, "wg");
        both.groups.insert(GroupId(2));
        let overlaps = find_in(&[
            (both, video()),
            (destination(2, DestinationKind::Domains, 2, "wan"), video()),
        ]);
        assert_eq!(overlaps[0].winner, Some(DestinationId(2)));
        assert_eq!(overlaps[0].why, Some(Why::DeviceOverAll));
    }

    #[test]
    fn a_network_and_a_host_in_it_share_only_the_host() {
        let typed = |a: &str| AddressEntry {
            origin: Origin::Manual,
            ..from("x", a)
        };
        let overlaps = find_in(&[
            (
                destination(1, DestinationKind::Addresses, 1, "wg"),
                vec![typed("203.0.113.0/24")],
            ),
            (
                destination(2, DestinationKind::Addresses, 2, "wan"),
                vec![typed("203.0.113.7")],
            ),
        ]);
        assert_eq!(overlaps[0].addresses, ["203.0.113.7/32"]);
    }

    #[test]
    fn many_shared_addresses_name_a_few_of_each_kind() {
        let typed = |a: &str| AddressEntry {
            origin: Origin::Manual,
            ..from("x", a)
        };
        let mut a: Vec<AddressEntry> = (1..=40)
            .map(|i| from(&format!("d{i}.example.com"), &format!("198.51.100.{i}")))
            .collect();
        a.push(typed("203.0.113.7"));
        let b: Vec<AddressEntry> = (1..=40)
            .map(|i| typed(&format!("198.51.100.{i}")))
            .chain([typed("203.0.113.7")])
            .collect();
        let overlaps = find_in(&[
            (destination(1, DestinationKind::Addresses, 1, "wg"), a),
            (destination(2, DestinationKind::Addresses, 2, "wan"), b),
        ]);
        assert_eq!(overlaps[0].domains.len(), SAMPLES);
        assert_eq!(
            overlaps[0].addresses,
            ["203.0.113.7/32"],
            "a sparse kind is still found"
        );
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
        assert_eq!(o.winner_exit, Some(ExitId("wan".into())));
        assert_eq!(o.why, Some(Why::DeviceOverNetwork));
    }

    /// The MacBook goes by the device rule; the guests by the address rule.
    #[test]
    fn a_winner_is_forecast_only_when_everyone_has_the_same() {
        let rules = |router_for_mac: bool| {
            let mut router = destination(1, DestinationKind::RouterDomains, 2, "wg");
            router.domains = vec!["example.com".into()];
            let mut domains = destination(2, DestinationKind::Domains, 1, "wan");
            if router_for_mac {
                router.groups.insert(GroupId(3));
                domains.groups.insert(GroupId(3));
            } else {
                // The device rule also holds the addresses: it wins both.
                router.kind = DestinationKind::Domains;
                router.groups.insert(GroupId(3));
                domains.kind = DestinationKind::RouterDomains;
                domains.domains = vec!["example.com".into()];
                domains.groups.insert(GroupId(3));
            }
            find_in(&[(router, video()), (domains, video())])
        };

        let split = rules(true);
        assert_eq!(split.len(), 1);
        assert_eq!(split[0].who.len(), 2, "{:?}", split[0].who);
        assert_eq!(
            (split[0].winner, split[0].why),
            (None, Some(Why::Split)),
            "each wins for one of them, not equally specific"
        );

        let agreed = rules(false);
        assert_eq!(agreed[0].who.len(), 2, "{:?}", agreed[0].who);
        assert_eq!(
            (agreed[0].winner, agreed[0].why),
            (Some(DestinationId(1)), Some(Why::Mixed)),
            "a device rule for the MacBook, an address rule for the guests"
        );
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
    fn a_pair_overlaps_whichever_rule_comes_first() {
        let mut router = destination(2, DestinationKind::RouterDomains, 1, "wg");
        router.domains = vec!["example.com".into()];
        let everything = destination(2, DestinationKind::Everything, 1, "wg");
        for second in [router, everything] {
            let first = destination(1, DestinationKind::Domains, 1, "wan");
            let overlaps = find_in(&[(first, video()), (second, Vec::new())]);
            assert_eq!(overlaps.len(), 1);
            assert_eq!(overlaps[0].domains, ["video.example.com"]);
        }
    }

    #[test]
    fn two_rules_of_all_traffic_share_everything() {
        let overlaps = find_in(&[
            (
                destination(1, DestinationKind::Everything, 1, "wg"),
                Vec::new(),
            ),
            (
                destination(2, DestinationKind::Everything, 1, "wan"),
                Vec::new(),
            ),
        ]);
        assert_eq!(overlaps.len(), 1);
        assert!(overlaps[0].everything);
    }

    #[test]
    fn all_traffic_meets_nothing_in_a_rule_that_holds_no_address() {
        let overlaps = find_in(&[
            (
                destination(1, DestinationKind::Everything, 1, "wg"),
                Vec::new(),
            ),
            (
                destination(2, DestinationKind::Domains, 1, "wan"),
                Vec::new(),
            ),
        ]);
        assert_eq!(overlaps, []);
    }

    #[test]
    fn router_domain_rules_meet_by_a_domain_they_both_name() {
        let router = |id: i64, exit: &str, domains: &[&str]| {
            let mut d = destination(id, DestinationKind::RouterDomains, 1, exit);
            d.domains = domains.iter().map(|d| d.to_string()).collect();
            (d, Vec::new())
        };
        let shared = find_in(&[
            router(1, "wg", &["example.com", "example.net"]),
            router(2, "wan", &["example.com"]),
        ]);
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].domains, ["example.com"]);
        let apart = find_in(&[
            router(1, "wg", &["example.com"]),
            router(2, "wan", &["example.org"]),
        ]);
        assert_eq!(apart, []);
    }

    #[test]
    fn a_router_domain_does_not_catch_other_names() {
        for domain in ["example.org", "ideo.example.com"] {
            let mut router = destination(1, DestinationKind::RouterDomains, 1, "wg");
            router.domains = vec![domain.into()];
            let overlaps = find_in(&[
                (router, Vec::new()),
                (destination(2, DestinationKind::Domains, 1, "wan"), video()),
            ]);
            assert_eq!(overlaps, [], "{domain}");
        }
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
