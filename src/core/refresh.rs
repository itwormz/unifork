//! Refresh of dynamic destinations: addresses fetched, guarded and kept as versions.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    net::IpAddr,
};

use serde::Serialize;

use super::settings::refresh::{load_settings, save_settings, validate};
use super::{
    CoreError, Service, SyncReport,
    guard::{Candidate, GuardContext, guard, sharp_change},
    plan::EffectiveModel,
    reason::Reason,
    source::{SourceConfig, aggregate, parse_list},
    sync::pending_sync,
};
use crate::{
    driver::{RouterDriver, RouterState},
    fetch::Fetcher,
    model::{
        AddressEntry, AddressValue, Destination, DestinationId, DestinationKind, DomainMoved,
        DropReason, Dropped, IpNet, Members, NewResolution, Origin, RefreshSettings, RefreshStatus,
        Resolution, ResolutionId, ResolutionStatus, Timestamp,
    },
    store::{Repo, StoreError},
};

/// More domains than this in a list fails the refresh.
const MAX_LIST_DOMAINS: usize = 1000;
/// After an error the next attempt comes at most this many seconds later.
const RETRY_SECONDS: u32 = 300;
const ROUTER_UNAVAILABLE: &str = "роутер недоступен — защиты не проверить";

/// What one refresh of a destination did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// The same addresses again; only their confirmation time moved.
    Unchanged,
    /// A new Current version, and what the sync right after it did: its report,
    /// or why it could not run. The version stays stored either way.
    NewCurrent(ResolutionId, Result<SyncReport, String>),
    /// A new set that waits for confirmation, with the reason.
    Held(ResolutionId, Reason),
    /// Nothing usable came back; the current version stays.
    Failed(String),
    /// The destination has no source to refresh.
    NotDynamic,
}

/// What one scheduler tick did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DueRun {
    /// The destinations that were due, in order.
    pub refreshed: Vec<(DestinationId, RefreshOutcome)>,
    /// The retried syncs of the others, with the report or why it could not run.
    pub synced: Vec<(DestinationId, Result<SyncReport, String>)>,
}

/// What a refresh would yield now, without storing anything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub entries: Vec<AddressEntry>,
    pub dropped: Vec<Dropped>,
    /// Download and resolution errors.
    pub errors: Vec<String>,
    /// More addresses than the router takes in one rule.
    pub over_limit: bool,
}

/// Effective destinations with a source that UniFork refreshes.
fn dynamic_destinations(repo: &Repo) -> Result<Vec<Destination>, StoreError> {
    let mut destinations = Vec::new();
    for stored in repo.destinations()? {
        let Some(d) = stored.effective().filter(|d| refreshed(d.kind)) else {
            continue;
        };
        if d.kind == DestinationKind::Addresses
            && !repo
                .addresses(d.id)?
                .iter()
                .any(|e| e.watch_domain.is_some())
        {
            continue;
        }
        destinations.push(d.clone());
    }
    Ok(destinations)
}

#[derive(Default, Serialize)]
pub struct RefreshSummary {
    last_success: Option<Timestamp>,
    next_due: Option<Timestamp>,
    errors: BTreeMap<String, String>,
}

impl RefreshSummary {
    pub fn include_failures(&mut self, run: &DueRun) {
        for (id, outcome) in &run.refreshed {
            if let RefreshOutcome::Failed(error) = outcome {
                self.errors
                    .entry(id.0.to_string())
                    .or_insert_with(|| error.clone());
            }
        }
    }
}

fn refresh_summary(repo: &Repo, now: Timestamp) -> Result<RefreshSummary, StoreError> {
    let mut summary = RefreshSummary::default();
    for d in dynamic_destinations(repo)? {
        let status = repo
            .refresh_status(d.id)?
            .filter(|s| s.config_hash == status_hash(&d));
        let next = status.as_ref().map_or(now, |s| s.next_due.max(now));
        summary.next_due = Some(summary.next_due.map_or(next, |earliest| earliest.min(next)));
        if let Some(status) = status {
            summary.last_success = summary.last_success.max(status.last_success);
            if let Some(error) = status.last_error {
                summary.errors.insert(d.id.0.to_string(), error);
            }
        }
    }
    Ok(summary)
}

fn lagging_destinations(repo: &Repo) -> Result<Vec<DestinationId>, StoreError> {
    Ok(pending_sync(&EffectiveModel::load(repo)?))
}

/// Whether a destination should be refreshed at `now`: never refreshed, its config changed
/// since the last attempt, or the attempt's `next_due` has come. `Addresses` (watched
/// domains) has no source config and passes an empty hash.
pub fn due(
    kind: DestinationKind,
    status: Option<&RefreshStatus>,
    config_hash: &str,
    now: Timestamp,
) -> bool {
    refreshed(kind) && status.is_none_or(|s| s.config_hash != config_hash || now >= s.next_due)
}

/// Whether the addresses went without a successful refresh for more than `stale_after`
/// intervals; a domain interval counts as `ttl_max`.
pub fn is_stale(
    status: &RefreshStatus,
    s: &RefreshSettings,
    kind: DestinationKind,
    now: Timestamp,
) -> bool {
    let interval = match kind {
        DestinationKind::Domains => i64::from(s.ttl_max),
        DestinationKind::List | DestinationKind::Addresses => list_interval(s),
        DestinationKind::RouterDomains | DestinationKind::Everything => return false,
    };
    let limit = interval.saturating_mul(i64::from(s.stale_after));
    status
        .last_success
        .is_none_or(|at| now.saturating_sub(at) > limit)
}

fn refreshed(kind: DestinationKind) -> bool {
    matches!(
        kind,
        DestinationKind::Domains | DestinationKind::List | DestinationKind::Addresses
    )
}

fn list_interval(s: &RefreshSettings) -> i64 {
    i64::from(s.list_minutes) * 60
}

/// The hash versions are kept under; `None` for kinds without a source config.
fn config_hash(d: &Destination) -> Option<String> {
    SourceConfig::of(d).map(|config| config.hash())
}

/// The hash a refresh status is kept under; empty for kinds without a source config.
fn status_hash(d: &Destination) -> String {
    config_hash(d).unwrap_or_default()
}

/// What a refresh needs from the store, read at once.
struct Inputs {
    settings: RefreshSettings,
    current: Option<Resolution>,
    /// The destination's own address list.
    manual: Vec<AddressEntry>,
    /// Members of the destination's groups.
    groups: Vec<Members>,
}

fn load_inputs(repo: &Repo, d: DestinationId, hash: &str) -> Result<Inputs, StoreError> {
    let used_by: BTreeSet<_> = repo
        .destinations()?
        .iter()
        .filter_map(|s| s.effective().filter(|v| v.id == d))
        .flat_map(|v| v.groups.iter().copied())
        .collect();
    let groups = repo
        .groups()?
        .iter()
        .filter_map(|g| g.effective().filter(|g| used_by.contains(&g.id)))
        .map(|g| g.members.clone())
        .collect();
    Ok(Inputs {
        settings: load_settings(repo)?,
        current: repo.current_resolution(d, hash)?,
        manual: repo.addresses(d)?,
        groups,
    })
}

fn effective_destination(repo: &Repo, id: DestinationId) -> Result<Destination, StoreError> {
    repo.destinations()?
        .iter()
        .find_map(|d| d.effective().filter(|d| d.id == id).cloned())
        .ok_or_else(|| StoreError::NotFound(format!("destinations #{}", id.0)))
}

/// Resolvers by priority (D6): the destination's own, then the settings, then the DHCP DNS
/// of the networks in the groups that use the destination. A group of all devices or of
/// devices only, or no group at all, stands for every local network.
fn choose_resolvers(
    d: &Destination,
    s: &RefreshSettings,
    state: &RouterState,
    groups: &[Members],
) -> Vec<IpAddr> {
    if !d.resolvers.is_empty() {
        return d.resolvers.clone();
    }
    if !s.resolvers.is_empty() {
        return s.resolvers.clone();
    }
    let every = groups.is_empty()
        || groups.iter().any(|m| match m {
            Members::All => true,
            Members::Some { networks, .. } => networks.is_empty(),
        });
    let chosen = |id| {
        every
            || groups
                .iter()
                .any(|m| matches!(m, Members::Some { networks, .. } if networks.contains(id)))
    };
    let mut out = Vec::new();
    for network in state.networks.iter().filter(|n| n.local && chosen(&n.id)) {
        for dns in &network.dhcp_dns {
            if !out.contains(dns) {
                out.push(*dns);
            }
        }
    }
    out
}

fn host(ip: IpAddr) -> AddressValue {
    let prefix = if ip.is_ipv4() { 32 } else { 128 };
    AddressValue::Net(IpNet::new(ip, prefix).expect("a full-length prefix is valid"))
}

fn holds(value: &AddressValue, ip: IpAddr) -> bool {
    match value {
        AddressValue::Net(net) => IpNet::new(ip, net.prefix()).as_ref() == Ok(net),
        AddressValue::Range(start, stop) => {
            start.is_ipv4() == ip.is_ipv4() && *start <= ip && ip <= *stop
        }
    }
}

/// The guard context and resolvers, from the router and the destination.
struct Surroundings {
    ctx: GuardContext,
    resolvers: Vec<IpAddr>,
    /// VPN servers whose names did not resolve; the guard is blind to them, so a refresh
    /// fails rather than store a set that may hold a server address.
    errors: Vec<String>,
}

/// Addresses gathered from a source, before the guards.
#[derive(Default)]
struct Sourced {
    fresh: Vec<Candidate>,
    /// Origins of the domains that got no answer this time.
    failed: Vec<Origin>,
    unparsable: Vec<Dropped>,
    errors: Vec<String>,
    /// The smallest TTL among the answers.
    ttl: Option<u32>,
    /// The source answered at all; when not, the refresh fails.
    answered: bool,
}

/// Steps 1–3 of a refresh: the guarded, aggregated set and what was dropped.
struct Gathered {
    entries: Vec<AddressEntry>,
    dropped: Vec<Dropped>,
    errors: Vec<String>,
    ttl: Option<u32>,
    answered: bool,
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    /// Lets the documentation ranges through the guards, so tests can use them.
    #[cfg(any(test, feature = "fake-driver"))]
    pub fn allow_test_ranges(&self) {
        let ranges = [
            "192.0.2.0/24",
            "198.51.100.0/24",
            "203.0.113.0/24",
            "2001:db8::/32",
        ]
        .iter()
        .filter_map(|text| match AddressValue::parse(text) {
            Ok(AddressValue::Net(net)) => Some(net),
            _ => None,
        })
        .collect();
        let _ = self.reserved_allowed.set(ranges);
    }

    /// Refreshes the effective config of a destination (D3): a `Domains` or `List`
    /// destination gets a guarded version of its addresses, an `Addresses` one has its
    /// watched domains checked. A new Current version is synced to the router right
    /// after it is stored, once the network is done with; a sync that could not run
    /// is reported in the outcome, and the next one catches up (P-R9).
    pub async fn refresh_destination(
        &self,
        id: DestinationId,
        now: Timestamp,
    ) -> Result<RefreshOutcome, CoreError> {
        let _refresh = self.refresh_run.lock().await;
        self.refresh_one(id, now).await
    }

    async fn refresh_one(
        &self,
        id: DestinationId,
        now: Timestamp,
    ) -> Result<RefreshOutcome, CoreError> {
        let d = self
            .store
            .read(move |repo| effective_destination(repo, id))
            .await?;
        let mut outcome = match d.kind {
            DestinationKind::Domains | DestinationKind::List => self.refresh_source(d, now).await?,
            DestinationKind::Addresses => self.watch_domains(d, now).await?,
            DestinationKind::RouterDomains | DestinationKind::Everything => {
                RefreshOutcome::NotDynamic
            }
        };
        if let RefreshOutcome::NewCurrent(_, synced) = &mut outcome {
            *synced = self
                .sync_destination(id, now)
                .await
                .map_err(|e| e.to_string());
        }
        Ok(outcome)
    }

    /// One scheduler tick: refreshes, one after another, every destination whose
    /// effective config is due (`Domains`, `List`, and `Addresses` with a watched
    /// domain), then retries the sync of dynamic destinations whose rules lag behind
    /// their Current version (P-R9). A failing destination is reported, not fatal.
    pub async fn refresh_due(&self, now: Timestamp) -> Result<DueRun, CoreError> {
        self.run_refresh(now, false).await
    }

    /// The same refresh and sync as a scheduler tick, without waiting for sources to be due.
    pub async fn refresh_now(&self, now: Timestamp) -> Result<DueRun, CoreError> {
        self.run_refresh(now, true).await
    }

    pub async fn refresh_summary(&self, now: Timestamp) -> Result<RefreshSummary, CoreError> {
        Ok(self
            .store
            .read(move |repo| refresh_summary(repo, now))
            .await?)
    }

    async fn run_refresh(&self, now: Timestamp, force: bool) -> Result<DueRun, CoreError> {
        let _refresh = self.refresh_run.lock().await;
        let (due_ids, lagging) = self
            .store
            .read(move |repo| {
                let mut ids = Vec::new();
                for d in dynamic_destinations(repo)? {
                    if force
                        || due(
                            d.kind,
                            repo.refresh_status(d.id)?.as_ref(),
                            &status_hash(&d),
                            now,
                        )
                    {
                        ids.push(d.id);
                    }
                }
                Ok((ids, lagging_destinations(repo)?))
            })
            .await?;
        let mut run = DueRun::default();
        for id in due_ids {
            let outcome = self
                .refresh_one(id, now)
                .await
                .unwrap_or_else(|e| RefreshOutcome::Failed(e.to_string()));
            run.refreshed.push((id, outcome));
        }
        for id in lagging {
            if run.refreshed.iter().any(|(done, _)| *done == id) {
                continue;
            }
            let report = self.sync_destination(id, now).await;
            run.synced.push((id, report.map_err(|e| e.to_string())));
        }
        Ok(run)
    }

    pub async fn refresh_settings(&self) -> Result<RefreshSettings, CoreError> {
        Ok(self.store.read(load_settings).await?)
    }

    /// Saves the settings once they pass `validate`.
    pub async fn set_refresh_settings(&self, s: RefreshSettings) -> Result<(), CoreError> {
        validate(&s).map_err(|reason| StoreError::Invalid(reason.into()))?;
        self.edit(move |repo| save_settings(repo, &s)).await
    }

    /// What `refresh_destination` would find for `d` now; stores nothing. Kinds without
    /// a source give an empty preview.
    pub async fn preview(&self, d: &Destination, now: Timestamp) -> Result<Preview, CoreError> {
        let Some(hash) = config_hash(d) else {
            return Ok(Preview::default());
        };
        let inputs = self.inputs(d.id, hash).await?;
        let gathered = self.gather(d, &inputs, now).await?;
        let over_limit = over_limit(&inputs.manual, &gathered.entries, self.max_addresses());
        Ok(Preview {
            entries: gathered.entries,
            dropped: gathered.dropped,
            errors: gathered.errors,
            over_limit,
        })
    }

    async fn inputs(&self, id: DestinationId, hash: String) -> Result<Inputs, CoreError> {
        Ok(self
            .store
            .read(move |repo| load_inputs(repo, id, &hash))
            .await?)
    }

    fn max_addresses(&self) -> usize {
        self.driver.capabilities().max_addresses
    }

    async fn refresh_source(
        &self,
        d: Destination,
        now: Timestamp,
    ) -> Result<RefreshOutcome, CoreError> {
        let hash = status_hash(&d);
        let inputs = self.inputs(d.id, hash.clone()).await?;
        let gathered = match self.gather(&d, &inputs, now).await {
            Ok(gathered) => gathered,
            Err(CoreError::Driver(_)) => {
                return Ok(RefreshOutcome::Failed(ROUTER_UNAVAILABLE.into()));
            }
            Err(e) => return Err(e),
        };
        let record = Record {
            destination: d.id,
            kind: d.kind,
            hash,
            limit: self.max_addresses(),
            inputs,
            now,
        };
        Ok(self
            .store
            .write(move |repo| record.write(repo, gathered))
            .await?)
    }

    /// Steps 1–3: guard context, candidates from the source, guards and aggregation.
    async fn gather(
        &self,
        d: &Destination,
        inputs: &Inputs,
        now: Timestamp,
    ) -> Result<Gathered, CoreError> {
        let surroundings = self.surroundings(d, inputs, now).await?;
        let current = inputs.current.as_ref();
        let sourced = match d.kind {
            DestinationKind::List => self.load_list(d, &surroundings.resolvers).await,
            _ => {
                let mut sourced = Sourced {
                    answered: d.domains.is_empty(),
                    ..Sourced::default()
                };
                let resolvers = &surroundings.resolvers;
                self.resolve_into(&mut sourced, &d.domains, resolvers, |domain| {
                    Origin::Domain(domain.into())
                })
                .await;
                sourced
            }
        };
        let ctx = &surroundings.ctx;
        let kept = carry_forward(current, &sourced.failed, &sourced.fresh);
        let (fresh, fresh_dropped) = guard(sourced.fresh, ctx);
        let carried_candidates = kept
            .iter()
            .map(|e| Candidate {
                value: e.value.clone(),
                origin: e.origin.clone(),
            })
            .collect();
        let (carried, carried_dropped) = guard(carried_candidates, ctx);
        let confirmed_at: HashMap<&AddressValue, Timestamp> =
            kept.iter().map(|e| (&e.value, e.last_confirmed)).collect();
        let members = fresh
            .into_iter()
            .map(|c| (c, now))
            .chain(carried.into_iter().map(|c| {
                let at = confirmed_at.get(&c.value).copied().unwrap_or(now);
                (c, at)
            }))
            .collect();
        let answered = sourced.answered && surroundings.errors.is_empty();
        let mut errors = surroundings.errors;
        errors.extend(sourced.errors);
        Ok(Gathered {
            entries: build_entries(members, current, now),
            dropped: [sourced.unparsable, fresh_dropped, carried_dropped].concat(),
            errors,
            ttl: sourced.ttl,
            answered,
        })
    }

    /// Step 1: what the guards keep out and which resolvers to ask. Fails when the router
    /// cannot be read.
    async fn surroundings(
        &self,
        d: &Destination,
        inputs: &Inputs,
        now: Timestamp,
    ) -> Result<Surroundings, CoreError> {
        let state = self.state(now).await?;
        let s = &inputs.settings;
        let resolvers = choose_resolvers(d, s, &state, &inputs.groups);
        let (exit_peers, errors) = self.exit_peers(&state, &resolvers).await;
        let lan = state
            .networks
            .iter()
            .filter(|n| n.local)
            .filter_map(|n| match AddressValue::parse(n.subnet.as_deref()?) {
                Ok(AddressValue::Net(net)) => Some(net),
                _ => None,
            })
            .collect();
        let ctx = GuardContext {
            lan,
            router: state
                .exits
                .iter()
                .flat_map(|e| e.addresses.clone())
                .collect(),
            exit_peers,
            resolvers: resolvers.clone(),
            widest_v4: s.widest_v4,
            widest_v6: s.widest_v6,
            internal: d.internal,
            reserved_allowed: self.reserved_allowed.get().cloned().unwrap_or_default(),
        };
        Ok(Surroundings {
            ctx,
            resolvers,
            errors,
        })
    }

    /// Addresses of the VPN servers of the exits; names go through the resolvers. A name
    /// that does not resolve is reported.
    async fn exit_peers(
        &self,
        state: &RouterState,
        resolvers: &[IpAddr],
    ) -> (Vec<IpAddr>, Vec<String>) {
        let mut peers = Vec::new();
        let mut names = Vec::new();
        for peer in state.exits.iter().filter_map(|e| e.peer.as_deref()) {
            match peer.parse::<IpAddr>() {
                Ok(ip) => peers.push(ip),
                Err(_) if !names.iter().any(|n| n == peer) => names.push(peer.to_string()),
                Err(_) => {}
            }
        }
        let mut errors = Vec::new();
        if names.is_empty() {
            return (peers, errors);
        }
        for lookup in self.fetcher.resolve(&names, resolvers).await {
            match lookup.result {
                Ok((ips, _)) if !ips.is_empty() => peers.extend(ips),
                Ok(_) => errors.push(format!("VPN-сервер {}: нет адресов", lookup.domain)),
                Err(e) => errors.push(format!("VPN-сервер {}: {e}", lookup.domain)),
            }
        }
        (peers, errors)
    }

    /// Step 2 for a list: its addresses as they are, its domains resolved.
    async fn load_list(&self, d: &Destination, resolvers: &[IpAddr]) -> Sourced {
        let mut sourced = Sourced::default();
        let Some(url) = &d.list_url else {
            sourced.errors.push("не задан адрес списка".into());
            return sourced;
        };
        let text = match self.fetcher.fetch_list(url).await {
            Ok(text) => text,
            Err(e) => {
                sourced.errors.push(format!("список: {e}"));
                return sourced;
            }
        };
        let parsed = parse_list(&text);
        sourced.unparsable = parsed
            .rejected
            .into_iter()
            .map(|(_, line, _)| Dropped {
                value: line,
                origin: Origin::List { domain: None },
                reason: DropReason::Unparsable,
            })
            .collect();
        if parsed.addresses.is_empty() && parsed.domains.is_empty() {
            // An empty or garbage page (an error page, HTML) is a broken download.
            sourced
                .errors
                .push("список: в ответе нет ни адресов, ни доменов".into());
            return sourced;
        }
        let mut seen = HashSet::new();
        let mut domains = parsed.domains;
        domains.retain(|domain| seen.insert(domain.clone()));
        if domains.len() > MAX_LIST_DOMAINS {
            sourced.errors.push(format!(
                "в списке {} доменов, допускается не больше {MAX_LIST_DOMAINS}",
                domains.len()
            ));
            return sourced;
        }
        sourced.answered = true;
        sourced.fresh = parsed
            .addresses
            .into_iter()
            .map(|value| Candidate {
                value,
                origin: Origin::List { domain: None },
            })
            .collect();
        self.resolve_into(&mut sourced, &domains, resolvers, |domain| Origin::List {
            domain: Some(domain.into()),
        })
        .await;
        sourced
    }

    /// Resolves `domains` into candidates; a domain without an answer is noted as failed.
    async fn resolve_into(
        &self,
        sourced: &mut Sourced,
        domains: &[String],
        resolvers: &[IpAddr],
        origin_of: impl Fn(&str) -> Origin,
    ) {
        if domains.is_empty() {
            return;
        }
        for lookup in self.fetcher.resolve(domains, resolvers).await {
            let origin = origin_of(&lookup.domain);
            let error = match lookup.result {
                Ok((ips, ttl)) if !ips.is_empty() => {
                    sourced.answered = true;
                    sourced.ttl = Some(sourced.ttl.map_or(ttl, |t| t.min(ttl)));
                    sourced.fresh.extend(ips.into_iter().map(|ip| Candidate {
                        value: host(ip),
                        origin: origin.clone(),
                    }));
                    continue;
                }
                Ok(_) => "нет адресов".to_string(),
                Err(e) => e.to_string(),
            };
            sourced.errors.push(format!("{}: {error}", lookup.domain));
            sourced.failed.push(origin);
        }
    }

    /// Step 6: checks the watched domains of manual addresses. Reports addresses whose
    /// domain now resolves elsewhere; creates no versions.
    async fn watch_domains(
        &self,
        d: Destination,
        now: Timestamp,
    ) -> Result<RefreshOutcome, CoreError> {
        let hash = status_hash(&d);
        let inputs = self.inputs(d.id, hash.clone()).await?;
        let mut watched: Vec<String> = Vec::new();
        for domain in inputs.manual.iter().filter_map(|e| e.watch_domain.as_ref()) {
            if !watched.contains(domain) {
                watched.push(domain.clone());
            }
        }
        if watched.is_empty() {
            return Ok(RefreshOutcome::NotDynamic);
        }
        let Ok(state) = self.state(now).await else {
            return Ok(RefreshOutcome::Failed(ROUTER_UNAVAILABLE.into()));
        };
        let resolvers = choose_resolvers(&d, &inputs.settings, &state, &inputs.groups);
        let mut answers = HashMap::new();
        let mut errors = Vec::new();
        for lookup in self.fetcher.resolve(&watched, &resolvers).await {
            match lookup.result {
                Ok((ips, _)) if !ips.is_empty() => {
                    answers.insert(lookup.domain, ips);
                }
                Ok(_) => errors.push(format!("{}: нет адресов", lookup.domain)),
                Err(e) => errors.push(format!("{}: {e}", lookup.domain)),
            }
        }
        let moved = inputs
            .manual
            .iter()
            .filter_map(|entry| {
                let domain = entry.watch_domain.as_ref()?;
                let ips = answers.get(domain)?;
                (!ips.iter().any(|ip| holds(&entry.value, *ip))).then(|| DomainMoved {
                    value: entry.value.clone(),
                    domain: domain.clone(),
                    now: ips.clone(),
                })
            })
            .collect();
        let attempt = Attempt {
            kind: d.kind,
            hash,
            errors,
            ttl: None,
            answered: !answers.is_empty(),
            domain_moved: moved,
        };
        let (id, settings) = (d.id, inputs.settings);
        let outcome = attempt.outcome_without_version();
        self.store
            .write(move |repo| attempt.save_status(repo, id, &settings, now))
            .await?;
        Ok(outcome)
    }
}

/// Members found for each aggregated value: the origin of the first, `first_seen` from the
/// current version when the value was there, the latest confirmation among them.
fn build_entries(
    members: Vec<(Candidate, Timestamp)>,
    current: Option<&Resolution>,
    now: Timestamp,
) -> Vec<AddressEntry> {
    let values = aggregate(members.iter().map(|(c, _)| c.value.clone()).collect());
    let slot: HashMap<AddressValue, usize> = values
        .iter()
        .enumerate()
        .map(|(i, v)| (v.clone(), i))
        .collect();
    let first_seen: HashMap<&AddressValue, Timestamp> = current
        .iter()
        .flat_map(|r| &r.entries)
        .map(|e| (&e.value, e.first_seen))
        .collect();
    let mut found: Vec<Option<(Origin, Timestamp)>> = vec![None; values.len()];
    for (candidate, confirmed) in members {
        let Some(i) = container(&slot, &candidate.value) else {
            continue;
        };
        match &mut found[i] {
            Some((_, latest)) => *latest = (*latest).max(confirmed),
            empty => *empty = Some((candidate.origin, confirmed)),
        }
    }
    values
        .into_iter()
        .zip(found)
        .filter_map(|(value, found)| {
            let (origin, last_confirmed) = found?;
            Some(AddressEntry {
                first_seen: first_seen.get(&value).copied().unwrap_or(now),
                value,
                origin,
                comment: String::new(),
                last_confirmed,
                watch_domain: None,
            })
        })
        .collect()
}

/// Entries of the current version kept, with their old confirmation time, while some
/// domains get no answer: those of a failed domain, and every merged network the fresh
/// answers do not cover, since it may hold a failed domain's address under another origin.
fn carry_forward(
    current: Option<&Resolution>,
    failed: &[Origin],
    fresh: &[Candidate],
) -> Vec<AddressEntry> {
    if failed.is_empty() {
        return Vec::new();
    }
    let covered: HashMap<AddressValue, usize> =
        aggregate(fresh.iter().map(|c| c.value.clone()).collect())
            .into_iter()
            .enumerate()
            .map(|(i, v)| (v, i))
            .collect();
    let merged = |value: &AddressValue| matches!(value, AddressValue::Net(net) if !net.is_host());
    current
        .iter()
        .flat_map(|r| &r.entries)
        .filter(|e| {
            failed.contains(&e.origin)
                || (merged(&e.value) && container(&covered, &e.value).is_none())
        })
        .cloned()
        .collect()
}

/// The aggregated value that took `value` in: itself, or the network around it.
fn container(slot: &HashMap<AddressValue, usize>, value: &AddressValue) -> Option<usize> {
    match value {
        AddressValue::Range(..) => slot.get(value).copied(),
        AddressValue::Net(net) => (0..=net.prefix()).rev().find_map(|prefix| {
            let outer = IpNet::new(net.addr(), prefix).ok()?;
            slot.get(&AddressValue::Net(outer)).copied()
        }),
    }
}

fn values_of(entries: &[AddressEntry]) -> BTreeSet<&AddressValue> {
    entries.iter().map(|e| &e.value).collect()
}

/// Whether the manual addresses and `entries` together exceed the router's limit.
fn over_limit(manual: &[AddressEntry], entries: &[AddressEntry], limit: usize) -> bool {
    let all = manual.iter().chain(entries).map(|e| e.value.clone());
    aggregate(all.collect()).len() > limit
}

/// The outcome of one attempt, as kept in the refresh status.
struct Attempt {
    kind: DestinationKind,
    hash: String,
    errors: Vec<String>,
    ttl: Option<u32>,
    answered: bool,
    domain_moved: Vec<DomainMoved>,
}

impl Attempt {
    fn outcome_without_version(&self) -> RefreshOutcome {
        if self.answered {
            RefreshOutcome::Unchanged
        } else {
            RefreshOutcome::Failed(self.errors.join("; "))
        }
    }

    /// Step 5: the status, with `next_due` by the TTL for domains, by the list interval
    /// otherwise, and soon after any error.
    fn save_status(
        self,
        repo: &Repo,
        d: DestinationId,
        s: &RefreshSettings,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        let wait = if !self.errors.is_empty() {
            i64::from(s.ttl_min.min(RETRY_SECONDS))
        } else if self.kind == DestinationKind::Domains {
            let ttl = self.ttl.unwrap_or(s.ttl_min);
            i64::from(ttl.max(s.ttl_min).min(s.ttl_max))
        } else {
            list_interval(s)
        };
        let previous = repo
            .refresh_status(d)?
            .filter(|p| p.config_hash == self.hash);
        let status = RefreshStatus {
            last_attempt: now,
            last_success: if self.answered {
                Some(now)
            } else {
                previous.and_then(|p| p.last_success)
            },
            last_error: (!self.errors.is_empty()).then(|| self.errors.join("; ")),
            next_due: now + wait,
            domain_moved: self.domain_moved,
            config_hash: self.hash,
        };
        repo.set_refresh_status(d, &status)
    }
}

/// Steps 4–5 for a source destination, in one store transaction.
struct Record {
    destination: DestinationId,
    kind: DestinationKind,
    hash: String,
    limit: usize,
    inputs: Inputs,
    now: Timestamp,
}

impl Record {
    fn write(self, repo: &Repo, gathered: Gathered) -> Result<RefreshOutcome, StoreError> {
        let d = self.destination;
        let s = &self.inputs.settings;
        let attempt = Attempt {
            kind: self.kind,
            hash: self.hash.clone(),
            errors: gathered.errors,
            ttl: gathered.ttl,
            answered: gathered.answered,
            domain_moved: Vec::new(),
        };
        let outcome = if gathered.answered {
            self.store_version(repo, gathered.entries, gathered.dropped)?
        } else {
            attempt.outcome_without_version()
        };
        attempt.save_status(repo, d, s, self.now)?;
        repo.prune_resolutions(d, self.now, s.keep_days, s.keep_count)?;
        Ok(outcome)
    }

    /// Step 4: compares with the current version of the same config.
    fn store_version(
        &self,
        repo: &Repo,
        entries: Vec<AddressEntry>,
        dropped: Vec<Dropped>,
    ) -> Result<RefreshOutcome, StoreError> {
        let d = self.destination;
        let current = repo.current_resolution(d, &self.hash)?;
        if let Some(current) = &current
            && values_of(&current.entries) == values_of(&entries)
        {
            repo.touch_resolution(current.id, &entries)?;
            // The set settled back: a held change no longer waits.
            repo.supersede_held(d, &self.hash, current.id)?;
            return Ok(RefreshOutcome::Unchanged);
        }
        let before = current.as_ref().map_or(0, |c| c.entries.len());
        let s = &self.inputs.settings;
        let hold = if entries.is_empty() {
            Some(Reason::EmptySet)
        } else if sharp_change(before, entries.len(), s.shrink, s.grow) {
            Some(Reason::SharpChange {
                before,
                after: entries.len(),
            })
        } else if over_limit(&self.inputs.manual, &entries, self.limit) {
            Some(Reason::OverRouterLimit)
        } else {
            None
        };
        let Some(reason) = hold else {
            let id =
                repo.add_resolution(self.version(ResolutionStatus::Current, entries, dropped))?;
            repo.make_current(id)?;
            repo.supersede_held(d, &self.hash, id)?;
            // Synced by `refresh_destination` once the store is released.
            return Ok(RefreshOutcome::NewCurrent(id, Ok(SyncReport::default())));
        };
        let status = ResolutionStatus::Held(reason.to_string());
        // The same set held for the same reason stays one version.
        let same = repo.resolutions(d)?.into_iter().find(|r| {
            r.config_hash == self.hash
                && r.status == status
                && values_of(&r.entries) == values_of(&entries)
        });
        let id = match same {
            Some(held) => {
                repo.touch_resolution(held.id, &entries)?;
                held.id
            }
            None => repo.add_resolution(self.version(status, entries, dropped))?,
        };
        // Only the newest held set waits for confirmation.
        repo.supersede_held(d, &self.hash, id)?;
        Ok(RefreshOutcome::Held(id, reason))
    }

    fn version(
        &self,
        status: ResolutionStatus,
        entries: Vec<AddressEntry>,
        dropped: Vec<Dropped>,
    ) -> NewResolution {
        NewResolution {
            destination: self.destination,
            config_hash: self.hash.clone(),
            created_at: self.now,
            status,
            entries,
            dropped,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::*;
    use crate::{
        driver::{
            Capabilities, DriverError, ExitKind, ExitStatus, RouterExit, RouterNetwork,
            RouterState, RuleOrder,
            fake::{FakeDriver, FakeOp},
        },
        fetch::{FetchError, fake::FakeFetcher},
        model::{
            AddressValue, DomainMoved, DropReason, ExitId, GroupId, Members, NetworkId, Origin,
            Ports, Resolution, ResolutionStatus,
        },
        store::{Entity, Store},
    };

    const NOW: Timestamp = 1_000_000;
    const LIST: &str = "https://lists.example.com/block.txt";

    type TestService = Service<FakeDriver, FakeFetcher>;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn value(text: &str) -> AddressValue {
        AddressValue::parse(text).unwrap()
    }

    fn network(id: &str, subnet: &str, dns: &[&str]) -> RouterNetwork {
        RouterNetwork {
            id: NetworkId(id.into()),
            name: id.into(),
            subnet: Some(subnet.into()),
            vlan: None,
            dhcp_dns: dns.iter().map(|d| ip(d)).collect(),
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

    /// LAN 192.168.1.0/24 and guest 192.168.2.0/24; WAN 198.51.100.1; VPN server 198.51.100.7.
    fn router_state(peer: &str) -> RouterState {
        RouterState {
            networks: vec![
                network("lan", "192.168.1.0/24", &["192.168.1.1"]),
                network("guest", "192.168.2.0/24", &["192.168.2.1", "192.168.1.1"]),
            ],
            clients: Vec::new(),
            exits: vec![
                exit("wan", ExitKind::Wan, &["198.51.100.1"], None),
                exit("vpn", ExitKind::WireGuard, &[], Some(peer)),
            ],
            rules: Vec::new(),
        }
    }

    fn service_with(driver: FakeDriver) -> TestService {
        let service = Service::new(driver, FakeFetcher::new(), Store::open_memory());
        service.allow_test_ranges();
        service
    }

    fn service() -> TestService {
        service_with(FakeDriver::new(router_state("198.51.100.7")))
    }

    fn destination(kind: DestinationKind) -> Destination {
        Destination {
            id: DestinationId(0),
            name: "Сайты".into(),
            kind,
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

    fn domains(names: &[&str]) -> Destination {
        Destination {
            domains: names.iter().map(|n| n.to_string()).collect(),
            ..destination(DestinationKind::Domains)
        }
    }

    fn list() -> Destination {
        Destination {
            list_url: Some(LIST.into()),
            ..destination(DestinationKind::List)
        }
    }

    async fn add(service: &TestService, d: Destination, entries: Vec<AddressEntry>) -> Destination {
        service
            .store()
            .write(move |repo| {
                let id = repo.save_destination_draft(None, d.clone(), entries)?;
                repo.promote(Entity::Destination(id))?;
                Ok(Destination { id, ..d })
            })
            .await
            .unwrap()
    }

    fn answer(service: &TestService, domain: &str, ips: &[&str], ttl: u32) {
        let ips = ips.iter().map(|i| ip(i)).collect();
        service.fetcher.set_lookup(domain, Ok((ips, ttl)));
    }

    fn serve_list(service: &TestService, text: &str) {
        service.fetcher.set_list(LIST, Ok(text.into()));
    }

    async fn current(service: &TestService, d: &Destination) -> Option<Resolution> {
        let (id, hash) = (d.id, config_hash(d).unwrap());
        service
            .store()
            .read(move |repo| repo.current_resolution(id, &hash))
            .await
            .unwrap()
    }

    async fn versions(service: &TestService, d: &Destination) -> Vec<Resolution> {
        let id = d.id;
        service
            .store()
            .read(move |repo| repo.resolutions(id))
            .await
            .unwrap()
    }

    async fn status(service: &TestService, d: &Destination) -> Option<RefreshStatus> {
        let id = d.id;
        service
            .store()
            .read(move |repo| repo.refresh_status(id))
            .await
            .unwrap()
    }

    fn values_of(entries: &[AddressEntry]) -> Vec<String> {
        entries.iter().map(|e| e.value.to_string()).collect()
    }

    fn reasons_of(dropped: &[Dropped]) -> Vec<(String, DropReason)> {
        dropped
            .iter()
            .map(|d| (d.value.clone(), d.reason))
            .collect()
    }

    #[tokio::test]
    async fn first_refresh_creates_current_version() {
        let service = service();
        let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
        answer(&service, "a.example.com", &["192.0.2.1", "192.0.2.10"], 600);

        let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

        let version = current(&service, &d).await.expect("current version");
        assert_eq!(
            outcome,
            RefreshOutcome::NewCurrent(version.id, Ok(SyncReport::default()))
        );
        assert_eq!(
            values_of(&version.entries),
            ["192.0.2.1/32", "192.0.2.10/32"]
        );
        for entry in &version.entries {
            assert_eq!(entry.origin, Origin::Domain("a.example.com".into()));
            assert_eq!((entry.first_seen, entry.last_confirmed), (NOW, NOW));
        }
        let status = status(&service, &d).await.unwrap();
        assert_eq!(status.last_success, Some(NOW));
        assert_eq!(status.last_error, None);
        assert_eq!(status.next_due, NOW + 600);
    }

    #[tokio::test]
    async fn same_set_only_touches_last_confirmed() {
        let service = service();
        let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
        answer(&service, "a.example.com", &["192.0.2.1"], 30);
        service.refresh_destination(d.id, NOW).await.unwrap();

        let later = NOW + 700;
        let outcome = service.refresh_destination(d.id, later).await.unwrap();

        assert_eq!(outcome, RefreshOutcome::Unchanged);
        assert_eq!(versions(&service, &d).await.len(), 1);
        let entry = &current(&service, &d).await.unwrap().entries[0];
        assert_eq!((entry.first_seen, entry.last_confirmed), (NOW, later));
        // A TTL below the minimum waits the minimum.
        assert_eq!(status(&service, &d).await.unwrap().next_due, later + 300);
    }

    #[tokio::test]
    async fn list_garbage_is_dropped_with_reasons() {
        let service = service();
        let d = add(&service, list(), Vec::new()).await;
        serve_list(
            &service,
            "0.0.0.0/0\n127.0.0.1\n192.168.1.20\n198.51.100.7\n\
             0.0.0.0 ads.example.com\n<b>x</b>\n203.0.113.0/24\n",
        );
        answer(&service, "ads.example.com", &["192.0.2.50"], 300);

        let preview = service.preview(&d, NOW).await.unwrap();

        let expected = [
            ("<b>x</b>".to_string(), DropReason::Unparsable),
            ("0.0.0.0/0".to_string(), DropReason::Unroutable),
            ("127.0.0.1/32".to_string(), DropReason::Loopback),
            ("192.168.1.20/32".to_string(), DropReason::RouterLan),
            ("198.51.100.7/32".to_string(), DropReason::VpnPeer),
        ];
        let by_value = |mut pairs: Vec<(String, DropReason)>| {
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            pairs
        };
        let sorted = by_value(expected.to_vec());
        assert_eq!(by_value(reasons_of(&preview.dropped)), sorted);
        assert!(preview.errors.is_empty(), "{:?}", preview.errors);
        assert!(!preview.over_limit);
        let entries: Vec<(String, Origin)> = preview
            .entries
            .iter()
            .map(|e| (e.value.to_string(), e.origin.clone()))
            .collect();
        assert_eq!(
            entries,
            [
                (
                    "192.0.2.50/32".to_string(),
                    Origin::List {
                        domain: Some("ads.example.com".into())
                    }
                ),
                ("203.0.113.0/24".to_string(), Origin::List { domain: None }),
            ]
        );
        assert!(
            versions(&service, &d).await.is_empty(),
            "preview stores nothing"
        );

        service.refresh_destination(d.id, NOW).await.unwrap();
        let version = current(&service, &d).await.unwrap();
        assert_eq!(version.entries, preview.entries);
        assert_eq!(by_value(reasons_of(&version.dropped)), sorted);
    }

    #[tokio::test]
    async fn failed_domain_keeps_previous_addresses() {
        let service = service();
        let d = add(
            &service,
            domains(&["a.example.com", "b.example.com"]),
            Vec::new(),
        )
        .await;
        answer(&service, "a.example.com", &["192.0.2.1"], 600);
        answer(&service, "b.example.com", &["192.0.2.20"], 600);
        service.refresh_destination(d.id, NOW).await.unwrap();

        let later = NOW + 600;
        answer(&service, "a.example.com", &["192.0.2.5"], 600);
        service
            .fetcher
            .set_lookup("b.example.com", Err(FetchError::Timeout));
        let outcome = service.refresh_destination(d.id, later).await.unwrap();

        let version = current(&service, &d).await.unwrap();
        assert_eq!(
            outcome,
            RefreshOutcome::NewCurrent(version.id, Ok(SyncReport::default()))
        );
        let kept: Vec<(String, Timestamp)> = version
            .entries
            .iter()
            .map(|e| (e.value.to_string(), e.last_confirmed))
            .collect();
        assert_eq!(
            kept,
            [
                ("192.0.2.5/32".to_string(), later),
                ("192.0.2.20/32".to_string(), NOW)
            ]
        );
        let status = status(&service, &d).await.unwrap();
        assert!(status.last_error.unwrap().contains("b.example.com"));
        assert_eq!(status.next_due, later + 300, "errors retry soon");
    }

    #[tokio::test]
    async fn sharp_shrink_is_held() {
        let service = service();
        let d = add(&service, list(), Vec::new()).await;
        // Even addresses never merge into a wider network.
        let hundred: Vec<String> = (0..100).map(|i| format!("203.0.113.{}", i * 2)).collect();
        serve_list(&service, &hundred.join("\n"));
        service.refresh_destination(d.id, NOW).await.unwrap();
        let before = current(&service, &d).await.unwrap();
        assert_eq!(before.entries.len(), 100);

        serve_list(&service, "203.0.113.2");
        let outcome = service.refresh_destination(d.id, NOW + 3600).await.unwrap();

        let RefreshOutcome::Held(held, reason) = outcome else {
            panic!("expected Held, got {outcome:?}");
        };
        assert_eq!(
            reason,
            Reason::SharpChange {
                before: 100,
                after: 1
            }
        );
        assert_eq!(current(&service, &d).await.unwrap().id, before.id);
        let versions = versions(&service, &d).await;
        let held = versions.iter().find(|v| v.id == held).unwrap();
        assert_eq!(
            held.status,
            ResolutionStatus::Held("резкое изменение: было 100, стало 1".into())
        );
        assert_eq!(values_of(&held.entries), ["203.0.113.2/32"]);
    }

    #[tokio::test]
    async fn html_page_keeps_last_good_set() {
        let service = service();
        let d = add(&service, list(), Vec::new()).await;
        serve_list(&service, "192.0.2.1\n192.0.2.3\n");
        service.refresh_destination(d.id, NOW).await.unwrap();
        let good = current(&service, &d).await.unwrap();

        // Only rejected lines: a broken download, not an empty set.
        serve_list(&service, "<html><body>Not found</body></html>\n");
        let preview = service.preview(&d, NOW + 3600).await.unwrap();
        assert_eq!(preview.dropped[0].reason, DropReason::Unparsable);
        assert!(!preview.errors.is_empty());
        let outcome = service.refresh_destination(d.id, NOW + 3600).await.unwrap();

        assert!(matches!(outcome, RefreshOutcome::Failed(_)), "{outcome:?}");
        assert_eq!(current(&service, &d).await.unwrap(), good);
        assert_eq!(versions(&service, &d).await.len(), 1);
        let status = status(&service, &d).await.unwrap();
        assert_eq!(status.last_success, Some(NOW));
        assert!(status.last_error.is_some());

        // Lines that parse but are all guarded away: an empty set, held.
        serve_list(&service, "192.168.1.5\n");
        for at in [NOW + 7200, NOW + 10_800] {
            let outcome = service.refresh_destination(d.id, at).await.unwrap();
            assert!(matches!(outcome, RefreshOutcome::Held(..)), "{outcome:?}");
        }
        let versions = versions(&service, &d).await;
        assert_eq!(versions.len(), 2, "the same held set stays one version");
        assert_eq!(current(&service, &d).await.unwrap().id, good.id);
    }

    #[tokio::test]
    async fn merged_address_of_failed_domain_survives() {
        let service = service();
        let d = add(
            &service,
            domains(&["a.example.com", "b.example.com"]),
            Vec::new(),
        )
        .await;
        answer(&service, "a.example.com", &["192.0.2.4"], 600);
        answer(&service, "b.example.com", &["192.0.2.5"], 600);
        service.refresh_destination(d.id, NOW).await.unwrap();
        assert_eq!(
            values_of(&current(&service, &d).await.unwrap().entries),
            ["192.0.2.4/31"]
        );

        service
            .fetcher
            .set_lookup("b.example.com", Err(FetchError::Timeout));
        let outcome = service.refresh_destination(d.id, NOW + 600).await.unwrap();

        assert_eq!(outcome, RefreshOutcome::Unchanged);
        assert_eq!(
            values_of(&current(&service, &d).await.unwrap().entries),
            ["192.0.2.4/31"]
        );
    }

    #[tokio::test]
    async fn settled_set_retires_held_version() {
        let service = service();
        let d = add(&service, list(), Vec::new()).await;
        let hundred: Vec<String> = (0..100).map(|i| format!("203.0.113.{}", i * 2)).collect();
        let hundred = hundred.join("\n");
        serve_list(&service, &hundred);
        service.refresh_destination(d.id, NOW).await.unwrap();
        let status_of = |versions: &[Resolution], id| {
            versions.iter().find(|v| v.id == id).unwrap().status.clone()
        };

        // A blip held, then the old set again: nothing waits any more.
        serve_list(&service, "203.0.113.2");
        let RefreshOutcome::Held(blip, _) =
            service.refresh_destination(d.id, NOW + 10).await.unwrap()
        else {
            panic!("expected Held");
        };
        serve_list(&service, &hundred);
        let outcome = service.refresh_destination(d.id, NOW + 20).await.unwrap();
        assert_eq!(outcome, RefreshOutcome::Unchanged);
        assert_eq!(
            status_of(&versions(&service, &d).await, blip),
            ResolutionStatus::Previous
        );

        // A blip held, then an ordinary new set: the held one is retired too.
        serve_list(&service, "203.0.113.2");
        let RefreshOutcome::Held(blip, _) =
            service.refresh_destination(d.id, NOW + 30).await.unwrap()
        else {
            panic!("expected Held");
        };
        serve_list(&service, &format!("{hundred}\n203.0.113.201"));
        let outcome = service.refresh_destination(d.id, NOW + 40).await.unwrap();
        assert!(
            matches!(outcome, RefreshOutcome::NewCurrent(..)),
            "{outcome:?}"
        );
        assert_eq!(
            status_of(&versions(&service, &d).await, blip),
            ResolutionStatus::Previous
        );
    }

    #[tokio::test]
    async fn new_held_supersedes_older_held() {
        let service = service();
        let d = add(&service, list(), Vec::new()).await;
        let even = |count: u32, base: u32| {
            (0..count)
                .map(|i| format!("203.0.113.{}", base + i * 2))
                .collect::<Vec<_>>()
                .join("\n")
        };
        serve_list(&service, &even(4, 0));
        service.refresh_destination(d.id, NOW).await.unwrap();
        let good = current(&service, &d).await.unwrap();

        serve_list(&service, &even(20, 100));
        let first = service.refresh_destination(d.id, NOW + 10).await.unwrap();
        serve_list(&service, &even(30, 101));
        let second = service.refresh_destination(d.id, NOW + 20).await.unwrap();

        let (RefreshOutcome::Held(first, _), RefreshOutcome::Held(second, _)) = (first, second)
        else {
            panic!("expected two held versions");
        };
        assert_ne!(first, second);
        let versions = versions(&service, &d).await;
        let status_of = |id| versions.iter().find(|v| v.id == id).unwrap().status.clone();
        assert!(matches!(status_of(second), ResolutionStatus::Held(_)));
        assert_eq!(status_of(first), ResolutionStatus::Previous);
        assert_eq!(status_of(good.id), ResolutionStatus::Current);
    }

    #[tokio::test]
    async fn broken_download_or_too_many_domains_fail_and_keep_current() {
        let service = service();
        let d = add(&service, list(), Vec::new()).await;
        serve_list(&service, "192.0.2.1\n");
        service.refresh_destination(d.id, NOW).await.unwrap();
        let good = current(&service, &d).await.unwrap();

        service.fetcher.set_list(LIST, Err(FetchError::TooLarge));
        let outcome = service.refresh_destination(d.id, NOW + 10).await.unwrap();
        assert!(matches!(outcome, RefreshOutcome::Failed(_)), "{outcome:?}");

        let many: Vec<String> = (0..1001).map(|i| format!("h{i}.example.com")).collect();
        serve_list(&service, &many.join("\n"));
        let outcome = service.refresh_destination(d.id, NOW + 20).await.unwrap();
        let RefreshOutcome::Failed(reason) = outcome else {
            panic!("expected Failed, got {outcome:?}");
        };
        assert!(reason.contains("1000"), "{reason}");

        assert_eq!(current(&service, &d).await.unwrap(), good);
        assert_eq!(versions(&service, &d).await.len(), 1);
        let status = status(&service, &d).await.unwrap();
        assert_eq!(status.last_success, Some(NOW));
        assert_eq!(status.last_error, Some(reason));
        assert_eq!(status.next_due, NOW + 20 + 300);
    }

    #[tokio::test]
    async fn over_router_limit_is_held() {
        let caps = Capabilities {
            kill_switch: true,
            router_domains: true,
            rule_order: RuleOrder::Undocumented,
            max_addresses: 2,
        };
        let service = service_with(FakeDriver::with_capabilities(
            router_state("198.51.100.7"),
            caps,
        ));
        let d = add(&service, list(), Vec::new()).await;
        serve_list(&service, "192.0.2.1\n192.0.2.3\n192.0.2.5\n");

        assert!(service.preview(&d, NOW).await.unwrap().over_limit);
        let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

        let RefreshOutcome::Held(_, reason) = outcome else {
            panic!("expected Held, got {outcome:?}");
        };
        assert_eq!(reason, Reason::OverRouterLimit);
        assert!(current(&service, &d).await.is_none());
    }

    #[tokio::test]
    async fn resolver_priority_destination_then_settings_then_dhcp() {
        let service = service();
        let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
        answer(&service, "a.example.com", &["192.0.2.1"], 600);
        let last_servers = |service: &TestService| service.fetcher.servers_used().pop().unwrap();

        // Not used by any group: DNS of every local network, without repeats.
        service.refresh_destination(d.id, NOW).await.unwrap();
        assert_eq!(
            last_servers(&service),
            [ip("192.168.1.1"), ip("192.168.2.1")]
        );

        // Used by a guest-only group: that network's DNS.
        let id = d.id;
        service
            .store()
            .write(move |repo| {
                let members = Members::some([NetworkId("guest".into())], [])
                    .map_err(|e| StoreError::Invalid(e.to_string()))?;
                let g: GroupId = repo.save_group_draft(None, "Гости".into(), members)?;
                repo.promote(Entity::Group(g))?;
                repo.save_routing(
                    id,
                    BTreeSet::from([g]),
                    vec![ExitId("vpn".into())],
                    true,
                    false,
                )?;
                repo.promote(Entity::Destination(id))
            })
            .await
            .unwrap();
        service.refresh_destination(d.id, NOW).await.unwrap();
        assert_eq!(
            last_servers(&service),
            [ip("192.168.2.1"), ip("192.168.1.1")]
        );

        // Settings come before DHCP.
        let settings = RefreshSettings {
            resolvers: vec![ip("192.0.2.53")],
            ..RefreshSettings::default()
        };
        service
            .store()
            .write(move |repo| save_settings(repo, &settings))
            .await
            .unwrap();
        service.refresh_destination(d.id, NOW).await.unwrap();
        assert_eq!(last_servers(&service), [ip("192.0.2.53")]);

        // The destination's own resolvers come first.
        let own = Destination {
            resolvers: vec![ip("198.51.100.53")],
            ..d.clone()
        };
        service.preview(&own, NOW).await.unwrap();
        assert_eq!(last_servers(&service), [ip("198.51.100.53")]);
    }

    #[tokio::test]
    async fn router_unavailable_fails_without_writing() {
        let service = service();
        let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
        answer(&service, "a.example.com", &["192.0.2.1"], 600);
        service
            .driver()
            .fail_next(FakeOp::Read, DriverError::Unavailable("offline".into()));

        let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

        assert_eq!(
            outcome,
            RefreshOutcome::Failed("роутер недоступен — защиты не проверить".into())
        );
        assert!(versions(&service, &d).await.is_empty());
        assert!(status(&service, &d).await.is_none());
        assert!(
            service.fetcher.servers_used().is_empty(),
            "nothing resolved"
        );
    }

    #[tokio::test]
    async fn vpn_peer_hostname_is_resolved_for_guards() {
        let service = service_with(FakeDriver::new(router_state("vpn.example.net")));
        let d = add(&service, list(), Vec::new()).await;
        serve_list(&service, "198.51.100.8\n192.0.2.1\n");

        let unresolved = service.preview(&d, NOW).await.unwrap();
        assert_eq!(
            values_of(&unresolved.entries),
            ["192.0.2.1/32", "198.51.100.8/32"]
        );
        assert!(unresolved.errors[0].contains("vpn.example.net"));

        answer(&service, "vpn.example.net", &["198.51.100.8"], 300);
        let resolved = service.preview(&d, NOW).await.unwrap();
        assert_eq!(values_of(&resolved.entries), ["192.0.2.1/32"]);
        assert_eq!(
            reasons_of(&resolved.dropped),
            [("198.51.100.8/32".to_string(), DropReason::VpnPeer)]
        );
        assert!(resolved.errors.is_empty());
    }

    #[tokio::test]
    async fn list_over_the_domain_limit_fails_fast() {
        let service = service();
        let d = add(&service, list(), Vec::new()).await;
        let text: String = (0..60_000).map(|i| format!("h{i}.example.com\n")).collect();
        serve_list(&service, &text);

        let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

        let RefreshOutcome::Failed(reason) = outcome else {
            panic!("expected a failure, got {outcome:?}");
        };
        assert!(reason.contains("60000"), "{reason}");
        assert!(
            service.fetcher.servers_used().is_empty(),
            "nothing resolved"
        );
    }

    #[tokio::test]
    async fn unresolved_vpn_peer_fails_the_refresh() {
        let service = service_with(FakeDriver::new(router_state("vpn.example.net")));
        let d = add(&service, list(), Vec::new()).await;
        serve_list(&service, "198.51.100.8\n192.0.2.1\n");

        let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

        let RefreshOutcome::Failed(reason) = outcome else {
            panic!("expected a failure, got {outcome:?}");
        };
        assert!(reason.contains("vpn.example.net"), "{reason}");
        assert!(current(&service, &d).await.is_none());
        let saved = status(&service, &d).await.unwrap();
        assert!(saved.last_error.is_some());
    }

    #[tokio::test]
    async fn watch_domain_reports_moved_address() {
        let service = service();
        let watched = |text: &str, domain: &str| AddressEntry {
            value: value(text),
            origin: Origin::Manual,
            comment: String::new(),
            first_seen: 0,
            last_confirmed: 0,
            watch_domain: Some(domain.into()),
        };
        let d = add(
            &service,
            destination(DestinationKind::Addresses),
            vec![
                watched("192.0.2.1", "a.example.com"),
                watched("192.0.2.2", "b.example.com"),
            ],
        )
        .await;
        answer(&service, "a.example.com", &["192.0.2.1"], 300);
        answer(&service, "b.example.com", &["192.0.2.9"], 300);

        let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

        assert_eq!(outcome, RefreshOutcome::Unchanged);
        assert!(versions(&service, &d).await.is_empty());
        let status = status(&service, &d).await.unwrap();
        assert_eq!(
            status.domain_moved,
            [DomainMoved {
                value: value("192.0.2.2"),
                domain: "b.example.com".into(),
                now: vec![ip("192.0.2.9")],
            }]
        );
        assert_eq!(status.next_due, NOW + 3600);
        assert!(service.driver().state().rules.is_empty());
    }

    fn ids(run: &DueRun) -> Vec<DestinationId> {
        run.refreshed.iter().map(|(id, _)| *id).collect()
    }

    #[tokio::test]
    async fn refresh_due_picks_only_due_destinations() {
        let service = service();
        let quick = add(&service, domains(&["a.example.com"]), Vec::new()).await;
        let medium = add(&service, domains(&["b.example.com"]), Vec::new()).await;
        let slow = add(&service, domains(&["c.example.com"]), Vec::new()).await;
        // Kinds and destinations that are never refreshed leave no status behind.
        let idle = add(
            &service,
            destination(DestinationKind::Addresses),
            Vec::new(),
        )
        .await;
        let everything = add(
            &service,
            destination(DestinationKind::Everything),
            Vec::new(),
        )
        .await;
        answer(&service, "a.example.com", &["192.0.2.1"], 300);
        answer(&service, "b.example.com", &["192.0.2.2"], 1000);
        answer(&service, "c.example.com", &["192.0.2.3"], 3000);

        let first = service.refresh_due(NOW).await.unwrap();
        assert_eq!(ids(&first), [quick.id, medium.id, slow.id]);
        let early = service.refresh_due(NOW + 299).await.unwrap();
        assert_eq!(early, DueRun::default());
        let second = service.refresh_due(NOW + 400).await.unwrap();
        assert_eq!(ids(&second), [quick.id]);
        let third = service.refresh_due(NOW + 1100).await.unwrap();
        assert_eq!(ids(&third), [quick.id, medium.id]);

        assert!(status(&service, &idle).await.is_none());
        assert!(status(&service, &everything).await.is_none());
    }

    #[tokio::test]
    async fn watched_addresses_are_due_like_domains() {
        let service = service();
        let watched = AddressEntry {
            value: value("192.0.2.1"),
            origin: Origin::Manual,
            comment: String::new(),
            first_seen: 0,
            last_confirmed: 0,
            watch_domain: Some("a.example.com".into()),
        };
        let d = add(
            &service,
            destination(DestinationKind::Addresses),
            vec![watched],
        )
        .await;
        answer(&service, "a.example.com", &["192.0.2.1"], 300);

        let run = service.refresh_due(NOW).await.unwrap();

        assert_eq!(run.refreshed, [(d.id, RefreshOutcome::Unchanged)]);
    }

    #[tokio::test]
    async fn new_config_is_due_immediately() {
        let service = service();
        let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
        answer(&service, "a.example.com", &["192.0.2.1"], 3000);
        answer(&service, "b.example.com", &["192.0.2.2"], 3000);
        service.refresh_due(NOW).await.unwrap();
        assert!(
            service
                .refresh_due(NOW + 1)
                .await
                .unwrap()
                .refreshed
                .is_empty()
        );

        let id = d.id;
        service
            .edit(move |repo| {
                let draft = Destination {
                    id,
                    ..domains(&["b.example.com"])
                };
                repo.save_destination_draft(Some(id), draft, Vec::new())?;
                Ok(())
            })
            .await
            .unwrap();
        let run = service.refresh_due(NOW + 2).await.unwrap();

        assert_eq!(ids(&run), [d.id]);
        assert!(matches!(run.refreshed[0].1, RefreshOutcome::NewCurrent(..)));
    }

    #[tokio::test]
    async fn invalid_settings_are_rejected() {
        let service = service();
        let defaults = RefreshSettings::default;
        let bad = [
            RefreshSettings {
                ttl_min: 59,
                ..defaults()
            },
            RefreshSettings {
                ttl_min: 600,
                ttl_max: 300,
                ..defaults()
            },
            RefreshSettings {
                ttl_max: 86_401,
                ..defaults()
            },
            RefreshSettings {
                list_minutes: 4,
                ..defaults()
            },
            RefreshSettings {
                list_minutes: 1441,
                ..defaults()
            },
            RefreshSettings {
                shrink: 0.0,
                ..defaults()
            },
            RefreshSettings {
                shrink: 1.0,
                ..defaults()
            },
            RefreshSettings {
                grow: 1.0,
                ..defaults()
            },
            RefreshSettings {
                grow: f64::NAN,
                ..defaults()
            },
            RefreshSettings {
                widest_v4: 33,
                ..defaults()
            },
            RefreshSettings {
                widest_v6: 129,
                ..defaults()
            },
            RefreshSettings {
                keep_count: 0,
                ..defaults()
            },
            RefreshSettings {
                resolvers: (1..=6).map(|n| ip(&format!("192.0.2.{n}"))).collect(),
                ..defaults()
            },
        ];
        for settings in bad {
            let result = service.set_refresh_settings(settings.clone()).await;
            assert!(
                matches!(result, Err(CoreError::Store(StoreError::Invalid(_)))),
                "{settings:?}: {result:?}"
            );
        }
        assert_eq!(service.refresh_settings().await.unwrap(), defaults());

        let good = RefreshSettings {
            ttl_min: 60,
            ttl_max: 86_400,
            list_minutes: 5,
            widest_v4: 32,
            widest_v6: 128,
            keep_count: 1,
            resolvers: (1..=5).map(|n| ip(&format!("192.0.2.{n}"))).collect(),
            ..defaults()
        };
        service.set_refresh_settings(good.clone()).await.unwrap();
        assert_eq!(service.refresh_settings().await.unwrap(), good);
    }

    #[test]
    fn due_and_stale_follow_settings() {
        use DestinationKind::{Addresses, Domains, Everything, List, RouterDomains};
        let status = RefreshStatus {
            config_hash: "h".into(),
            last_attempt: NOW,
            last_success: Some(NOW),
            last_error: None,
            next_due: NOW + 600,
            domain_moved: Vec::new(),
        };
        assert!(due(Domains, None, "h", NOW));
        assert!(due(Addresses, None, "", NOW));
        assert!(!due(Domains, Some(&status), "h", NOW + 599));
        assert!(due(Domains, Some(&status), "h", NOW + 600));
        assert!(
            due(List, Some(&status), "other", NOW),
            "a new config is due at once"
        );
        assert!(!due(Everything, None, "h", NOW));
        assert!(!due(RouterDomains, None, "h", NOW));

        let s = RefreshSettings {
            list_minutes: 10,
            ..RefreshSettings::default()
        };
        // Domains: three times ttl_max (3600 s).
        assert!(!is_stale(&status, &s, Domains, NOW + 3 * 3600));
        assert!(is_stale(&status, &s, Domains, NOW + 3 * 3600 + 1));
        // Lists: three times list_minutes.
        assert!(!is_stale(&status, &s, List, NOW + 1800));
        assert!(is_stale(&status, &s, List, NOW + 1801));
        assert!(!is_stale(&status, &s, Everything, NOW + 1_000_000));
        let never = RefreshStatus {
            last_success: None,
            ..status
        };
        assert!(is_stale(&never, &s, Domains, NOW));
    }

    #[tokio::test]
    async fn settings_default_until_saved() {
        let store = Store::open_memory();
        let loaded = store.read(load_settings).await.unwrap();
        assert_eq!(loaded, RefreshSettings::default());
        let custom = RefreshSettings {
            list_minutes: 15,
            ..RefreshSettings::default()
        };
        let saved = custom.clone();
        store
            .write(move |repo| save_settings(repo, &saved))
            .await
            .unwrap();
        assert_eq!(store.read(load_settings).await.unwrap(), custom);
    }
}
