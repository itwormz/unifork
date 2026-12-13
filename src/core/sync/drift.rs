//! Router rules changed outside UniFork, by hand or by another UniFork:
//! UniFork follows the router. A rule it wrote that no longer holds what it
//! wrote is taken into the applied state, field by field, and a draft keeps
//! only what it changed itself. A rule deleted on the router turns its
//! destination off; a new rule is imported as the first run would.
//!
//! The addresses of a destination UniFork tracks by domains or a list are the
//! exception: a hand edit of them waits for the user's choice, to keep the
//! router's list or to write the tracked one again. Until then the router's
//! list stands, as the sync does not write over a rule changed outside.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::{
    core::{
        CoreError, Service,
        events::{self, kind},
        import::{import_new_rules, is_placeholder, joinable_groups, rule_name},
        ipcheck::CHECK_RULE,
        plan::{
            DestinationEntry, EffectiveModel, hand_edit, normalized, rule_names, sources_of,
            target_of,
        },
        reason::Reason,
        sync::Synced,
    },
    driver::{DriverError, RouterDriver, RouterRule, RouterState, RuleTarget},
    fetch::Fetcher,
    model::{
        AddressEntry, AddressValue, Destination, DestinationId, DestinationKind, Group, GroupId,
        Level, Members, Origin, Resolution, ResolutionId, RuleId, Timestamp,
    },
    store::{Draft, Entity, Repo, StoreError},
};

/// How many added or removed addresses a hand edit names.
const SAMPLES: usize = 10;

/// What the router changed in a rule UniFork wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Name,
    Enabled,
    KillSwitch,
    Exit,
    Sources,
    /// The ports of a tracked list; its addresses are a hand edit instead.
    Ports,
    /// What a rule of a fixed kind leads to: addresses, domains or everything.
    Target,
}

impl Field {
    fn code(self) -> &'static str {
        match self {
            Field::Name => "name",
            Field::Enabled => "enabled",
            Field::KillSwitch => "kill_switch",
            Field::Exit => "exit",
            Field::Sources => "sources",
            Field::Ports => "ports",
            Field::Target => "target",
        }
    }
}

/// Tracked addresses edited on the router by hand, waiting for a choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HandEdit {
    #[serde(skip)]
    router: Vec<AddressValue>,
    /// How many addresses the rule holds on the router.
    router_count: usize,
    /// How many addresses tracking gives now: what writing it again puts back.
    tracked_count: usize,
    /// When the tracked addresses were resolved.
    tracked_at: Timestamp,
    /// Some of the addresses only the router has, and how many there are.
    added: Vec<String>,
    added_count: usize,
    /// Some of the tracked addresses the router lacks, and how many there are.
    removed: Vec<String>,
    removed_count: usize,
    /// The look the edit was shown in, as one token: Keep and Restore act on
    /// this edit only, not on a later one of the rule or of tracking.
    revision: String,
    /// The rule's revision on the router.
    #[serde(skip)]
    pub(super) rule_revision: String,
    /// The tracked version shown, which Restore writes.
    #[serde(skip)]
    pub(super) tracked: ResolutionId,
}

impl HandEdit {
    fn new(
        router: Vec<AddressValue>,
        tracked: &[AddressValue],
        version: &Resolution,
        rule_revision: String,
    ) -> HandEdit {
        let (on_router, by_tracking): (BTreeSet<_>, BTreeSet<_>) =
            (router.iter().collect(), tracked.iter().collect());
        let sample = |from: &BTreeSet<&AddressValue>, without: &BTreeSet<&AddressValue>| {
            let all: Vec<String> = from.difference(without).map(|v| v.to_string()).collect();
            let count = all.len();
            (all.into_iter().take(SAMPLES).collect(), count)
        };
        let (added, added_count) = sample(&on_router, &by_tracking);
        let (removed, removed_count) = sample(&by_tracking, &on_router);
        HandEdit {
            router_count: on_router.len(),
            tracked_count: by_tracking.len(),
            router,
            tracked_at: version.created_at,
            added,
            added_count,
            removed,
            removed_count,
            revision: format!("{rule_revision}#{}", version.id.0),
            rule_revision,
            tracked: version.id,
        }
    }
}

/// What Keep found under the write lock.
enum Kept {
    /// Kept, under this destination name.
    Done(String),
    NoEdit,
    /// The rule changed again since the user saw the edit.
    Moved,
}

/// How the router differs from what UniFork wrote.
#[derive(Debug, Default)]
struct Drift {
    changed: Vec<(DestinationId, BTreeSet<Field>)>,
    /// Destinations whose rule the router lacks, with that rule.
    gone: Vec<(DestinationId, RuleId)>,
    new: Vec<RouterRule>,
    hand_edits: BTreeMap<DestinationId, HandEdit>,
}

impl Drift {
    fn of(model: &EffectiveModel, state: &RouterState) -> Drift {
        let mut drift = Drift::default();
        let names = UniforkNames::of(model);
        for (&id, entry) in &model.destinations {
            let (Some(destination), Some(rule_id)) = (&entry.stored.applied, &entry.rule_id) else {
                continue;
            };
            // UniFork never writes these, so it has nothing to compare.
            if destination.read_only.is_some() {
                continue;
            }
            let Some(live) = live_rule(state, rule_id) else {
                drift.gone.push((id, rule_id.clone()));
                continue;
            };
            let Some(groups) = applied_groups(model, destination) else {
                continue;
            };
            let mut fields = BTreeSet::new();
            if !names.gave(id, destination, &live.name) {
                fields.insert(Field::Name);
            }
            if live.enabled != destination.enabled {
                fields.insert(Field::Enabled);
            }
            if live.kill_switch != destination.kill_switch {
                fields.insert(Field::KillSwitch);
            }
            if !destination.exits.contains(&live.exit) {
                fields.insert(Field::Exit);
            }
            if !groups.is_empty() && live.sources != sources_of(&groups) && nameable(&live.sources)
            {
                fields.insert(Field::Sources);
            }
            if let Some(edit) = target_drift(entry, destination, live, &mut fields) {
                drift.hand_edits.insert(id, edit);
            }
            if !fields.is_empty() {
                drift.changed.push((id, fields));
            }
        }
        drift.new = new_rules(model, state);
        drift
    }

    fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.gone.is_empty() && self.new.is_empty()
    }
}

/// The hand edits of tracked addresses on the router, by destination.
pub fn hand_edits(
    model: &EffectiveModel,
    state: &RouterState,
) -> BTreeMap<DestinationId, HandEdit> {
    Drift::of(model, state).hand_edits
}

fn live_rule<'a>(state: &'a RouterState, id: &RuleId) -> Option<&'a RouterRule> {
    state.rules.iter().find(|r| r.id.as_ref() == Some(id))
}

/// The applied groups of an applied destination; `None` when one has no
/// applied state, as then what UniFork wrote is unknown.
fn applied_groups<'a>(
    model: &'a EffectiveModel,
    destination: &Destination,
) -> Option<Vec<&'a Group>> {
    destination
        .groups
        .iter()
        .map(|g| model.groups.get(g)?.applied.as_ref())
        .collect()
}

/// The rule names UniFork gives the applied destinations.
struct UniforkNames {
    assigned: BTreeMap<DestinationId, String>,
    /// Names more than one applied destination has.
    shared: BTreeSet<String>,
}

impl UniforkNames {
    fn of(model: &EffectiveModel) -> UniforkNames {
        let applied = model.applied_only();
        let mut seen = BTreeSet::new();
        let shared = applied
            .destinations
            .values()
            .filter_map(|e| e.stored.applied.as_ref())
            .filter(|d| !seen.insert(d.name.clone()))
            .map(|d| d.name.clone())
            .collect();
        UniforkNames {
            assigned: rule_names(&applied),
            shared,
        }
    }

    /// Whether UniFork named the rule `rule`: the name Apply writes for it
    /// (a destination without one writes no rule and keeps its own),
    /// or, while another destination has its name, that name with any
    /// suffix, as which of them takes which suffix follows the others.
    fn gave(&self, id: DestinationId, destination: &Destination, rule: &str) -> bool {
        self.assigned.get(&id).unwrap_or(&destination.name) == rule
            || (self.shared.contains(&destination.name) && same_name(rule, &destination.name))
    }
}

/// `base` itself, or with " (2)"… as UniFork names a rule when another
/// destination had the name first (R18).
fn same_name(rule: &str, base: &str) -> bool {
    rule == base
        || rule
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix(" ("))
            .and_then(|rest| rest.strip_suffix(')'))
            .is_some_and(|n| n.parse::<u32>().is_ok())
}

/// Sources a group can hold: an empty list means the rule names sources
/// UniFork does not read.
fn nameable(sources: &Members) -> bool {
    !matches!(sources, Members::Some { networks, devices } if networks.is_empty() && devices.is_empty())
}

/// Marks a changed target or ports in `fields`. For a tracked list, addresses
/// unlike both the version written and the Current one are a hand edit.
fn target_drift(
    entry: &DestinationEntry,
    destination: &Destination,
    live: &RouterRule,
    fields: &mut BTreeSet<Field>,
) -> Option<HandEdit> {
    match destination.kind {
        DestinationKind::Domains | DestinationKind::List => {
            // Another kind of target on a tracked list is left to the queue.
            let RuleTarget::Addresses { ports, .. } = &live.target else {
                return None;
            };
            if *ports != destination.ports {
                fields.insert(Field::Ports);
            }
            let (values, tracked, current) = hand_edit(entry, live)?;
            Some(HandEdit::new(
                values.to_vec(),
                &tracked,
                current,
                live.revision.clone(),
            ))
        }
        DestinationKind::Addresses
        | DestinationKind::RouterDomains
        | DestinationKind::Everything => {
            if matches!(live.target, RuleTarget::Unsupported { .. }) {
                return None;
            }
            let written = target_of(destination, &entry.applied_addresses, None).ok();
            if written.map(|t| normalized(&t)) != Some(normalized(&live.target)) {
                fields.insert(Field::Target);
            }
            None
        }
    }
}

/// Rules no destination links to and no destination would link to on its next
/// apply (R18), UniFork's own check rule aside.
fn new_rules(model: &EffectiveModel, state: &RouterState) -> Vec<RouterRule> {
    // A placeholder's rule whose sources UniFork reads now is imported again,
    // into the placeholder.
    let readable = |e: &DestinationEntry| {
        e.stored.applied.as_ref().is_some_and(is_placeholder)
            && e.rule_id
                .as_ref()
                .and_then(|id| live_rule(state, id))
                .is_some_and(|rule| nameable(&rule.sources))
    };
    let linked: BTreeSet<&RuleId> = model
        .destinations
        .values()
        .filter(|e| !readable(e))
        .filter_map(|e| e.rule_id.as_ref())
        .collect();
    // A destination already linked takes no other rule by its name.
    let planned: BTreeSet<String> = rule_names(model)
        .into_iter()
        .filter(|(id, _)| model.destinations[id].rule_id.is_none())
        .map(|(_, name)| name)
        .collect();
    state
        .rules
        .iter()
        .filter(|r| r.name != CHECK_RULE && !planned.contains(&r.name))
        .filter(|r| r.id.as_ref().is_some_and(|id| !linked.contains(id)))
        .cloned()
        .collect()
}

/// One journal line.
type Line = (
    Level,
    &'static str,
    String,
    BTreeMap<String, String>,
    String,
);

/// Takes the router's side of `drift` into the store; `gone` are the
/// destinations to turn off. Returns the journal lines.
fn take(
    repo: &Repo,
    model: &EffectiveModel,
    state: &RouterState,
    drift: &Drift,
    gone: &BTreeSet<(DestinationId, RuleId)>,
    now: Timestamp,
) -> Result<Vec<Line>, StoreError> {
    let mut lines = Vec::new();
    for (id, fields) in &drift.changed {
        let entry = &model.destinations[id];
        let Some(live) = entry.rule_id.as_ref().and_then(|r| live_rule(state, r)) else {
            continue;
        };
        let (name, draft_taken) = adopt(repo, model, entry, live, fields, now)?;
        let codes: Vec<&str> = fields.iter().map(|f| f.code()).collect();
        let mut params = events::params(Some(&name), None);
        params.insert("fields".into(), codes.join(","));
        let (params, text) = if draft_taken {
            (
                events::variant(params, "draft"),
                format!("Changes to \"{name}\" are already on the router: taken as applied"),
            )
        } else {
            (
                events::variant(params, "router"),
                format!("Rule \"{name}\" was changed on the router: UniFork took the changes"),
            )
        };
        lines.push((Level::Info, kind::RULE_CHANGED, object(*id), params, text));
    }
    for (id, _) in drift.gone.iter().filter(|missed| gone.contains(missed)) {
        let name = turn_off(repo, &model.destinations[id])?;
        lines.push((
            Level::Warn,
            kind::RULE_GONE,
            object(*id),
            events::params(Some(&name), None),
            format!("Rule \"{name}\" was deleted on the router: the destination is turned off"),
        ));
    }
    if !drift.new.is_empty() {
        for id in import_new_rules(repo, &drift.new, now)? {
            let name = repo
                .destinations()?
                .into_iter()
                .find_map(|s| s.applied.filter(|d| d.id == id))
                .map(|d| d.name)
                .unwrap_or_default();
            lines.push((
                Level::Info,
                kind::RULE_NEW,
                object(id),
                events::params(Some(&name), None),
                format!("New rule \"{name}\" on the router: added to UniFork"),
            ));
        }
    }
    Ok(lines)
}

fn object(id: DestinationId) -> String {
    Entity::Destination(id).object_id()
}

/// Takes the changed `fields` of the live rule into the applied destination.
/// Returns its name and whether the draft over it is gone, the router having
/// taken all it changed.
fn adopt(
    repo: &Repo,
    model: &EffectiveModel,
    entry: &DestinationEntry,
    live: &RouterRule,
    fields: &BTreeSet<Field>,
    now: Timestamp,
) -> Result<(String, bool), StoreError> {
    let Some(old) = entry.stored.applied.clone() else {
        return Ok((String::new(), false));
    };
    let mut new = old.clone();
    let mut addresses = None;
    for field in fields {
        match field {
            Field::Name => new.name = rule_name(live),
            Field::Enabled => new.enabled = live.enabled,
            Field::KillSwitch => new.kill_switch = live.kill_switch,
            Field::Exit => {
                new.exits.retain(|e| *e != live.exit);
                new.exits.insert(0, live.exit.clone());
            }
            Field::Sources => {
                new.groups = BTreeSet::from([group_for(repo, model, entry, &live.sources)?]);
            }
            Field::Ports => {
                if let RuleTarget::Addresses { ports, .. } = &live.target {
                    new.ports = ports.clone();
                }
            }
            Field::Target => {
                addresses = take_target(&mut new, &live.target, &entry.applied_addresses, now)
            }
        }
    }
    let id = old.id;
    repo.adopt_destination(new.clone(), addresses.as_deref())?;
    repo.set_active_exit(id, Some(&live.exit))?;
    let applied_addresses = addresses.unwrap_or_else(|| entry.applied_addresses.clone());
    let draft_taken = keep_draft(repo, entry, &old, &new, &applied_addresses)?;
    Ok((new.name, draft_taken))
}

/// Lays the draft over the new applied state: a field the draft changed keeps
/// the draft's value, the rest follows `new`. Returns whether the draft is gone.
fn keep_draft(
    repo: &Repo,
    entry: &DestinationEntry,
    old: &Destination,
    new: &Destination,
    applied_addresses: &[AddressEntry],
) -> Result<bool, StoreError> {
    let Some(Draft::Upsert(draft)) = &entry.stored.draft else {
        return Ok(false);
    };
    let merged = merge(draft, old, new);
    let draft_addresses = merge_addresses(entry, applied_addresses);
    let gone = merged == *new && noted(&draft_addresses) == noted(applied_addresses);
    repo.save_destination_draft(Some(new.id), merged, draft_addresses)?;
    Ok(gone)
}

/// The drafted list laid over the router's `adopted` one: the draft's own
/// additions and removals against the old applied list, the rest as the
/// router has it. What the draft wrote about an address stays.
fn merge_addresses(entry: &DestinationEntry, adopted: &[AddressEntry]) -> Vec<AddressEntry> {
    let in_list =
        |list: &[AddressEntry], value: &AddressValue| list.iter().any(|e| e.value == *value);
    let (drafted, applied) = (&entry.addresses, &entry.applied_addresses);
    let mut list: Vec<_> = adopted
        .iter()
        .filter(|e| in_list(drafted, &e.value) || !in_list(applied, &e.value))
        .map(|e| with_drafted_note(entry, e))
        .collect();
    let added: Vec<_> = drafted
        .iter()
        .filter(|e| !in_list(applied, &e.value) && !in_list(&list, &e.value))
        .cloned()
        .collect();
    list.extend(added);
    list
}

/// The addresses with what people wrote about them.
fn noted(list: &[AddressEntry]) -> BTreeSet<(&AddressValue, (&str, Option<&str>))> {
    list.iter().map(|e| (&e.value, note(e))).collect()
}

/// What people write about an address: its comment and the domain it is
/// watched through.
fn note(entry: &AddressEntry) -> (&str, Option<&str>) {
    (&entry.comment, entry.watch_domain.as_deref())
}

/// `adopted` with the note the draft gave its address, where the draft
/// changed the applied one.
fn with_drafted_note(entry: &DestinationEntry, adopted: &AddressEntry) -> AddressEntry {
    let value = &adopted.value;
    let drafted = entry.addresses.iter().find(|e| e.value == *value);
    let applied = entry.applied_addresses.iter().find(|e| e.value == *value);
    match drafted {
        Some(d) if applied.is_none_or(|a| note(a) != note(d)) => AddressEntry {
            comment: d.comment.clone(),
            watch_domain: d.watch_domain.clone(),
            ..adopted.clone()
        },
        _ => adopted.clone(),
    }
}

/// `draft` with every field it left as `old` taken from `new`. The kind, its
/// domains and its list go together.
fn merge(draft: &Destination, old: &Destination, new: &Destination) -> Destination {
    fn pick<T: PartialEq + Clone>(draft: &T, old: &T, new: &T) -> T {
        if draft == old {
            new.clone()
        } else {
            draft.clone()
        }
    }
    let source = |d: &Destination| (d.kind, d.domains.clone(), d.list_url.clone());
    let (kind, domains, list_url) = pick(&source(draft), &source(old), &source(new));
    Destination {
        id: draft.id,
        name: pick(&draft.name, &old.name, &new.name),
        kind,
        domains,
        list_url,
        ports: pick(&draft.ports, &old.ports, &new.ports),
        resolvers: pick(&draft.resolvers, &old.resolvers, &new.resolvers),
        internal: pick(&draft.internal, &old.internal, &new.internal),
        read_only: pick(&draft.read_only, &old.read_only, &new.read_only),
        groups: pick(&draft.groups, &old.groups, &new.groups),
        exits: pick(&draft.exits, &old.exits, &new.exits),
        enabled: pick(&draft.enabled, &old.enabled, &new.enabled),
        kill_switch: pick(&draft.kill_switch, &old.kill_switch, &new.kill_switch),
    }
}

/// The group for the rule's new sources, without changing a group others
/// share: a new group of the destination's draft with exactly these members
/// (applied now), else an applied group with them, else a new "Group N".
fn group_for(
    repo: &Repo,
    model: &EffectiveModel,
    entry: &DestinationEntry,
    sources: &Members,
) -> Result<GroupId, StoreError> {
    let drafted = entry
        .stored
        .effective()
        .map(|d| d.groups.clone())
        .unwrap_or_default();
    for id in drafted {
        let Some(stored) = model.groups.get(&id) else {
            continue;
        };
        if stored.applied.is_none() && stored.effective().is_some_and(|g| g.members == *sources) {
            repo.promote(Entity::Group(id))?;
            return Ok(id);
        }
    }
    if let Some(group) = joinable_groups(repo)?
        .into_iter()
        .find(|g| g.members == *sources)
    {
        return Ok(group.id);
    }
    let taken = model
        .groups
        .values()
        .filter_map(|g| g.effective().or(g.applied.as_ref()))
        .filter_map(|g| g.name.strip_prefix("Group ")?.parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    let id = repo.save_group_draft(None, format!("Group {}", taken + 1), sources.clone())?;
    repo.promote(Entity::Group(id))?;
    Ok(id)
}

/// Makes `destination` a destination of the live target's kind. Returns the
/// new address list for an address target, keeping what is known of each
/// address that stays.
fn take_target(
    destination: &mut Destination,
    target: &RuleTarget,
    known: &[AddressEntry],
    now: Timestamp,
) -> Option<Vec<AddressEntry>> {
    destination.list_url = None;
    match target {
        RuleTarget::Addresses { values, ports } => {
            destination.kind = DestinationKind::Addresses;
            destination.domains.clear();
            destination.ports = ports.clone();
            Some(entries(values, known, now))
        }
        RuleTarget::RouterDomains { domains, ports } => {
            destination.kind = DestinationKind::RouterDomains;
            destination.domains = domains.clone();
            destination.ports = ports.clone();
            None
        }
        RuleTarget::Everything => {
            destination.kind = DestinationKind::Everything;
            destination.domains.clear();
            destination.ports = Default::default();
            None
        }
        RuleTarget::Unsupported { .. } => None,
    }
}

/// Address entries for `values`: a known entry for a known address, else one
/// imported now.
fn entries(values: &[AddressValue], known: &[AddressEntry], now: Timestamp) -> Vec<AddressEntry> {
    values
        .iter()
        .map(|value| {
            known
                .iter()
                .find(|e| e.value == *value)
                .cloned()
                .unwrap_or_else(|| AddressEntry {
                    value: value.clone(),
                    origin: Origin::Imported,
                    comment: String::new(),
                    first_seen: now,
                    last_confirmed: now,
                    watch_domain: None,
                })
        })
        .collect()
}

/// A destination whose rule is gone from the router: off, and linked to no
/// rule. Turning it on creates the rule again.
fn turn_off(repo: &Repo, entry: &DestinationEntry) -> Result<String, StoreError> {
    let Some(old) = entry.stored.applied.clone() else {
        return Ok(String::new());
    };
    let id = old.id;
    let new = Destination {
        enabled: false,
        ..old.clone()
    };
    repo.adopt_destination(new.clone(), None)?;
    repo.set_destination_rule(id, None)?;
    repo.set_active_exit(id, None)?;
    repo.set_destination_synced(id, None)?;
    keep_draft(repo, entry, &old, &new, &entry.applied_addresses)?;
    Ok(new.name)
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    /// Follows what changed on the router since UniFork wrote it, as `state`
    /// shows it, and journals each new hand edit of tracked addresses once.
    /// Hand edits present at the first look are not journaled. Skipped when a
    /// write finished after `state` was read: the rules may have moved since,
    /// so neither a miss nor a hand edit seen in it counts.
    pub async fn note_drift(&self, now: Timestamp, state: &RouterState) {
        let read_at = self.watch().read_at_write;
        let guard = self.lock_write().await;
        if self.write_count() != read_at {
            guard.release_unwritten();
            return;
        }
        let model = match self.store.read(EffectiveModel::load).await {
            Ok(model) => model,
            Err(error) => {
                eprintln!("drift: {error}");
                guard.release_unwritten();
                return;
            }
        };
        let drift = Drift::of(&model, state);
        self.note_hand_edits(now, &model, &drift.hand_edits).await;
        let gone: BTreeSet<(DestinationId, RuleId)> = {
            let mut watch = self.watch();
            let missed: BTreeSet<_> = drift.gone.iter().cloned().collect();
            let twice = missed.intersection(&watch.gone_once).cloned().collect();
            watch.gone_once = missed;
            twice
        };
        if drift.changed.is_empty() && gone.is_empty() && drift.new.is_empty() {
            guard.release_unwritten();
            return;
        }
        // The drafts are read again inside the write: an edit since must not be lost.
        let state = state.clone();
        let lines = self
            .store
            .write(move |repo| {
                let model = EffectiveModel::load(repo)?;
                let drift = Drift::of(&model, &state);
                if drift.is_empty() {
                    return Ok(Vec::new());
                }
                // The changes and their journal entries go in together: a
                // change without its entry would not be seen again to retry.
                let lines = take(repo, &model, &state, &drift, &gone, now)?;
                for (level, kind, object, params, text) in &lines {
                    repo.add_event(now, *level, kind, object, params, text)?;
                }
                Ok(lines)
            })
            .await;
        drop(guard);
        match lines {
            Ok(lines) => {
                for (level, kind, object, _, text) in lines {
                    events::print(level, kind, &object, &text);
                }
            }
            Err(error) => eprintln!("drift: {error}"),
        }
    }

    /// Journals each hand edit once: a later edit of the same rule to another
    /// list is news again, and so is an edit whose entry was not written.
    async fn note_hand_edits(
        &self,
        now: Timestamp,
        model: &EffectiveModel,
        edits: &BTreeMap<DestinationId, HandEdit>,
    ) {
        let news: Vec<(DestinationId, Vec<AddressValue>)> = {
            let mut watch = self.watch();
            let Some(known) = watch.hand_edits.as_mut() else {
                let seen = edits.iter().map(|(&id, e)| (id, e.router.clone()));
                watch.hand_edits = Some(seen.collect());
                return;
            };
            known.retain(|id, _| edits.contains_key(id));
            edits
                .iter()
                .filter(|&(id, edit)| known.get(id) != Some(&edit.router))
                .map(|(&id, edit)| (id, edit.router.clone()))
                .collect()
        };
        for (id, router) in news {
            let name = model
                .destinations
                .get(&id)
                .and_then(|e| e.stored.applied.as_ref())
                .map(|d| d.name.clone())
                .unwrap_or_default();
            let written = self
                .record(
                    now,
                    Level::Warn,
                    kind::HAND_EDIT,
                    &object(id),
                    events::params(Some(&name), None),
                    format!("\"{name}\": addresses were changed on the router by hand: updates wait for your choice"),
                )
                .await;
            if let (true, Some(known)) = (written, self.watch().hand_edits.as_mut()) {
                known.insert(id, router);
            }
        }
    }

    /// Keeps the router's hand-edited addresses: the destination becomes a
    /// fixed list of them and is no longer tracked. The router is not written.
    /// `revision` is the rule's revision the user saw the edit in; a later
    /// edit is a conflict, to be shown before it is kept.
    pub async fn keep_hand_edit(
        &self,
        id: DestinationId,
        revision: String,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        let state = self.driver.read_state().await?;
        // The look is newer than the cached one, whatever the choice comes to.
        self.refresh();
        let name = self
            .store
            .write(move |repo| {
                let model = EffectiveModel::load(repo)?;
                let Some(edit) = Drift::of(&model, &state).hand_edits.remove(&id) else {
                    return Ok(Kept::NoEdit);
                };
                if edit.revision != revision {
                    return Ok(Kept::Moved);
                }
                let entry = &model.destinations[&id];
                let Some(old) = entry.stored.applied.clone() else {
                    return Ok(Kept::NoEdit);
                };
                // Known entries keep what they were: a typed address its note,
                // a resolved one the domain it came from.
                let resolved = [&entry.applied_resolved, &entry.synced, &entry.resolved];
                let known: Vec<AddressEntry> = entry
                    .applied_addresses
                    .iter()
                    .cloned()
                    .chain(
                        resolved
                            .into_iter()
                            .flatten()
                            .flat_map(|v| v.entries.iter().cloned()),
                    )
                    .collect();
                let mut new = old.clone();
                new.kind = DestinationKind::Addresses;
                new.domains.clear();
                new.list_url = None;
                let addresses = entries(&edit.router, &known, now);
                repo.adopt_destination(new.clone(), Some(&addresses))?;
                repo.set_destination_synced(id, None)?;
                keep_draft(repo, entry, &old, &new, &addresses)?;
                Ok(Kept::Done(new.name))
            })
            .await?;
        let name = match name {
            Kept::Done(name) => name,
            Kept::NoEdit => return Err(CoreError::NoHandEdit),
            Kept::Moved => return Err(CoreError::Driver(DriverError::Conflict)),
        };
        if let Some(seen) = self.watch().hand_edits.as_mut() {
            seen.remove(&id);
        }
        self.record(
            now,
            Level::Info,
            kind::HAND_EDIT_KEPT,
            &object(id),
            events::params(Some(&name), None),
            format!("\"{name}\": the router's addresses are kept as a fixed list"),
        )
        .await;
        Ok(())
    }

    /// Writes the tracked addresses over a hand edit on the router, and
    /// nothing else of the rule. `revision` is the rule's revision the user
    /// saw the edit in; a later change of the rule is a conflict.
    pub async fn restore_tracking(
        &self,
        id: DestinationId,
        revision: String,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let _guard = self.lock_write().await;
        let state = self.driver.read_state().await?;
        // The look is newer than the cached one, whatever the choice comes to.
        self.refresh();
        let (edit, name) = self
            .store
            .read(move |repo| {
                let model = EffectiveModel::load(repo)?;
                let name = model.name_of(&object(id)).unwrap_or_default();
                Ok((Drift::of(&model, &state).hand_edits.remove(&id), name))
            })
            .await?;
        let Some(edit) = edit else {
            return Err(CoreError::NoHandEdit);
        };
        if edit.revision != revision {
            return Err(CoreError::Driver(DriverError::Conflict));
        }
        let synced = self.sync_one(id, Some(&edit)).await;
        self.refresh();
        match synced? {
            Synced::Done => {}
            // The rule went away or changed shape since the look the notice
            // was for: the same as a newer revision of it.
            Synced::Moved | Synced::Skipped(Reason::ChangedOnRouter) => {
                return Err(CoreError::Driver(DriverError::Conflict));
            }
            Synced::Skipped(reason) => {
                return Err(CoreError::Store(StoreError::Invalid(reason.to_string())));
            }
            Synced::Failed(e) => return Err(e),
            Synced::Nothing => return Err(CoreError::NoHandEdit),
        }
        if let Some(seen) = self.watch().hand_edits.as_mut() {
            seen.remove(&id);
        }
        self.record(
            now,
            Level::Info,
            kind::HAND_EDIT_RESTORED,
            &object(id),
            events::params(Some(&name), None),
            format!("\"{name}\": the tracked addresses are back on the router"),
        )
        .await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::{
        core::ItemResult,
        core::{
            plan::{EffectiveModel, PlanKind},
            sync::tests::{
                LATER, NOW, TestService, answer, answer_for, applied_once, apply_all, manual,
                members, refresh, rule_id, rule_of, service, set, setup, sites, targets, value,
            },
        },
        driver::{RouterDriver, fake::FakeOp},
        model::{ExitId, PortSpec, Ports},
    };

    /// One look of the router watch at `now`; each look must use a later
    /// `now`, so the router is read again.
    async fn look(service: &TestService, now: Timestamp) {
        let state = service.observe(now).await.expect("router read");
        service.note_drift(now, &state).await;
    }

    async fn model(service: &TestService) -> EffectiveModel {
        service.store().read(EffectiveModel::load).await.unwrap()
    }

    async fn applied(service: &TestService, d: DestinationId) -> Destination {
        let model = model(service).await;
        model.destinations[&d].stored.applied.clone().unwrap()
    }

    async fn kinds(service: &TestService) -> Vec<String> {
        let mut events = service.events(None, 100).await.unwrap();
        events.reverse();
        events.into_iter().map(|e| e.kind).collect()
    }

    async fn last_event(service: &TestService) -> crate::model::Event {
        service.events(None, 1).await.unwrap().remove(0)
    }

    /// A fixed list of addresses for the LAN group through "vpn", applied.
    async fn fixed(service: &TestService) -> DestinationId {
        let (d, _) = setup(service, Vec::new(), &["lan"]).await;
        service
            .store()
            .write(move |repo| {
                let mut destination = sites(&[]);
                destination.kind = DestinationKind::Addresses;
                destination.groups = BTreeSet::from([GroupId(1)]);
                destination.exits = vec![ExitId("vpn".into())];
                repo.save_destination_draft(Some(d), destination, manual(&["192.0.2.10"]))?;
                Ok(())
            })
            .await
            .unwrap();
        apply_all(service).await;
        d
    }

    #[tokio::test]
    async fn a_suffix_given_by_hand_is_a_rename_one_unifork_gave_is_not() {
        let service = service();
        let d = fixed(&service).await;
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.name = "Сайты (2)".into());

        look(&service, NOW).await;

        assert_eq!(
            applied(&service, d).await.name,
            "Сайты (2)",
            "no other has the name"
        );

        let other = service
            .store()
            .write(move |repo| {
                let mut destination = sites(&[]);
                destination.name = "Twin".into();
                destination.kind = DestinationKind::Addresses;
                destination.groups = BTreeSet::from([GroupId(1)]);
                destination.exits = vec![ExitId("vpn".into())];
                let other = repo.save_destination_draft(
                    None,
                    destination.clone(),
                    manual(&["192.0.2.20"]),
                )?;
                destination.id = d;
                repo.save_destination_draft(Some(d), destination, manual(&["192.0.2.10"]))?;
                Ok(other)
            })
            .await
            .unwrap();
        apply_all(&service).await;
        assert_eq!(rule_of(&service, d).await.name, "Twin");
        assert_eq!(rule_of(&service, other).await.name, "Twin (2)");
        let before = kinds(&service).await.len();

        look(&service, LATER).await;

        assert_eq!(
            kinds(&service).await.len(),
            before,
            "the names UniFork gave"
        );
        assert_eq!(applied(&service, other).await.name, "Twin");
    }

    #[tokio::test]
    async fn a_router_change_is_taken_only_with_its_journal_entry() {
        let service = service();
        let d = fixed(&service).await;
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.name = "Office".into());
        let fail = |fail| service.store().write(move |repo| repo.fail_journal(fail));
        fail(true).await.unwrap();

        look(&service, NOW).await;

        fail(false).await.unwrap();
        assert_eq!(applied(&service, d).await.name, "Сайты", "not taken yet");
        look(&service, LATER).await;
        assert_eq!(applied(&service, d).await.name, "Office");
        assert_eq!(last_event(&service).await.kind, kind::RULE_CHANGED);
    }

    #[tokio::test]
    async fn a_rule_edited_by_hand_is_taken_as_applied() {
        let service = service();
        let d = fixed(&service).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.kill_switch = true;
            r.exit = ExitId("wan".into());
            r.name = "Office".into();
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.10"), value("192.0.2.11")],
                ports: Ports::default(),
            };
        });

        look(&service, NOW).await;

        let destination = applied(&service, d).await;
        assert!(destination.kill_switch);
        assert_eq!(
            destination.exits,
            [ExitId("wan".into()), ExitId("vpn".into())]
        );
        assert_eq!(destination.name, "Office");
        let model = model(&service).await;
        let entry = &model.destinations[&d];
        let values: Vec<_> = entry
            .applied_addresses
            .iter()
            .map(|e| e.value.clone())
            .collect();
        assert_eq!(values, [value("192.0.2.10"), value("192.0.2.11")]);
        assert_eq!(
            entry.applied_addresses[0].origin,
            Origin::Manual,
            "known entries stay"
        );
        assert_eq!(entry.active_exit, Some(ExitId("wan".into())));
        assert!(
            service.plan(NOW).await.unwrap().is_empty(),
            "nothing to write back"
        );
        let line = last_event(&service).await;
        assert_eq!(line.kind, kind::RULE_CHANGED);
        assert_eq!(line.object, format!("destination:{}", d.0));
        assert_eq!(line.params["name"], "Office");
        assert_eq!(line.params["fields"], "name,kill_switch,exit,target");

        look(&service, NOW + 10).await;
        let changed = kinds(&service).await;
        assert_eq!(
            changed.iter().filter(|k| *k == kind::RULE_CHANGED).count(),
            1
        );
    }

    #[tokio::test]
    async fn ports_changed_by_hand_on_a_tracked_list_are_taken() {
        let service = service();
        let (d, _, _) = applied_once(&service).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            if let RuleTarget::Addresses { ports, .. } = &mut r.target {
                *ports = Ports::parse("443").unwrap();
            }
        });

        look(&service, NOW).await;

        assert_eq!(
            applied(&service, d).await.ports,
            Ports::parse("443").unwrap()
        );
        assert_eq!(last_event(&service).await.params["fields"], "ports");
    }

    #[tokio::test]
    async fn sources_unknown_to_unifork_leave_the_groups_and_the_rest_is_taken() {
        let service = service();
        let d = fixed(&service).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.name = "Office".into();
            r.sources = Members::Some {
                networks: BTreeSet::new(),
                devices: BTreeSet::new(),
            };
        });

        look(&service, NOW).await;

        let destination = applied(&service, d).await;
        assert_eq!(destination.groups, BTreeSet::from([GroupId(1)]));
        assert_eq!(
            destination.name, "Office",
            "the rest of the change is taken"
        );
        assert_eq!(last_event(&service).await.params["fields"], "name");
    }

    #[tokio::test]
    async fn a_draft_the_router_already_carries_is_gone() {
        let service = service();
        let d = fixed(&service).await;
        service
            .store()
            .write(move |repo| {
                repo.save_routing(
                    d,
                    BTreeSet::from([GroupId(1)]),
                    vec![ExitId("vpn".into())],
                    true,
                    true,
                )
            })
            .await
            .unwrap();
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.kill_switch = true);

        look(&service, NOW).await;

        let model = model(&service).await;
        assert!(model.destinations[&d].stored.draft.is_none());
        assert!(
            model.destinations[&d]
                .stored
                .applied
                .as_ref()
                .unwrap()
                .kill_switch
        );
        let events = service.events(None, 1).await.unwrap();
        assert_eq!(
            events[0].params.get("variant").map(String::as_str),
            Some("draft")
        );
    }

    #[tokio::test]
    async fn a_draft_keeps_what_it_changed_and_takes_the_rest() {
        let service = service();
        let d = fixed(&service).await;
        service
            .store()
            .write(move |repo| {
                repo.save_routing(
                    d,
                    BTreeSet::from([GroupId(1)]),
                    vec![ExitId("vpn".into())],
                    false,
                    false,
                )
            })
            .await
            .unwrap();
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.kill_switch = true);

        look(&service, NOW).await;

        let model = model(&service).await;
        let stored = &model.destinations[&d].stored;
        assert!(stored.applied.as_ref().unwrap().kill_switch);
        let Some(Draft::Upsert(draft)) = &stored.draft else {
            panic!("the draft stays");
        };
        assert!(!draft.enabled, "the draft's own change");
        assert!(draft.kill_switch, "the router's change");
    }

    #[tokio::test]
    async fn a_drafted_note_outlives_a_router_change_of_the_list() {
        let service = service();
        let d = fixed(&service).await;
        service
            .store()
            .write(move |repo| {
                let destination = repo
                    .destinations()?
                    .into_iter()
                    .find_map(|s| s.applied.filter(|x| x.id == d))
                    .unwrap();
                let mut addresses = manual(&["192.0.2.10"]);
                addresses[0].comment = "office".into();
                addresses[0].watch_domain = Some("office.example.com".into());
                repo.save_destination_draft(Some(d), destination, addresses)?;
                Ok(())
            })
            .await
            .unwrap();
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.10"), value("198.51.100.1")],
                ports: Ports::default(),
            };
        });

        look(&service, NOW).await;

        let model = model(&service).await;
        let entry = &model.destinations[&d];
        assert!(entry.stored.draft.is_some(), "the comment is still a draft");
        let line = last_event(&service).await;
        assert_eq!(
            line.params["variant"], "router",
            "the draft is not on the router"
        );
        let drafted: BTreeMap<_, _> = entry
            .addresses
            .iter()
            .map(|e| (e.value.clone(), note(e)))
            .collect();
        assert_eq!(
            drafted,
            BTreeMap::from([
                (value("192.0.2.10"), ("office", Some("office.example.com"))),
                (value("198.51.100.1"), ("", None)),
            ])
        );
    }

    #[tokio::test]
    async fn a_drafted_list_keeps_its_own_changes_over_the_routers_list() {
        let service = service();
        let d = fixed(&service).await;
        service
            .store()
            .write(move |repo| {
                let destination = repo
                    .destinations()?
                    .into_iter()
                    .find_map(|s| s.applied.filter(|x| x.id == d))
                    .unwrap();
                repo.save_destination_draft(Some(d), destination, manual(&["192.0.2.11"]))?;
                Ok(())
            })
            .await
            .unwrap();
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.10"), value("198.51.100.1")],
                ports: Ports::default(),
            };
        });

        look(&service, NOW).await;

        let model = model(&service).await;
        let entry = &model.destinations[&d];
        assert!(entry.stored.draft.is_some());
        let drafted: BTreeSet<_> = entry.addresses.iter().map(|e| e.value.clone()).collect();
        assert_eq!(
            drafted,
            BTreeSet::from([value("192.0.2.11"), value("198.51.100.1")]),
            "the draft still drops .10 and adds .11; the router's new address stays"
        );
    }

    #[tokio::test]
    async fn a_rule_deleted_on_the_router_turns_the_destination_off_on_the_second_look() {
        let service = service();
        let d = fixed(&service).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_delete(&rule);

        look(&service, NOW).await;
        assert!(applied(&service, d).await.enabled, "one miss is not enough");

        look(&service, NOW + 10).await;
        let model = model(&service).await;
        let entry = &model.destinations[&d];
        assert!(!entry.stored.applied.as_ref().unwrap().enabled);
        assert_eq!(entry.rule_id, None);
        assert!(service.plan(NOW + 10).await.unwrap().is_empty());
        assert_eq!(kinds(&service).await.last().unwrap(), kind::RULE_GONE);
    }

    #[tokio::test]
    async fn a_miss_of_the_rule_before_does_not_count_for_the_new_one() {
        let service = service();
        let d = fixed(&service).await;
        service
            .driver()
            .external_delete(&rule_id(&service, d).await);
        look(&service, NOW).await;
        // A draft makes Apply compare the destination and create its rule again.
        service
            .store()
            .write(move |repo| {
                let groups = BTreeSet::from([GroupId(1)]);
                repo.save_routing(d, groups, vec![ExitId("vpn".into())], true, true)
            })
            .await
            .unwrap();
        apply_all(&service).await;
        let again = rule_id(&service, d).await;
        service.driver().external_delete(&again);

        look(&service, NOW + 10).await;

        assert!(
            applied(&service, d).await.enabled,
            "the new rule's first miss"
        );
        look(&service, NOW + 20).await;
        assert!(!applied(&service, d).await.enabled);
    }

    #[tokio::test]
    async fn a_rule_made_on_the_router_is_imported_into_its_group() {
        let service = service();
        let d = fixed(&service).await;
        let mut made = rule_of(&service, d).await;
        made.id = None;
        made.name = "Made by hand".into();
        service.driver().create_rule(&made).await.unwrap();

        look(&service, NOW).await;

        let model = model(&service).await;
        let new: Vec<&Destination> = model
            .destinations
            .values()
            .filter_map(|e| e.stored.applied.as_ref())
            .filter(|d| d.name == "Made by hand")
            .collect();
        assert_eq!(new.len(), 1);
        assert_eq!(
            new[0].groups,
            BTreeSet::from([GroupId(1)]),
            "joins the group of the same members"
        );
        assert_eq!(model.groups.len(), 1);
        assert!(service.plan(NOW).await.unwrap().is_empty());
        let line = last_event(&service).await;
        assert_eq!(line.kind, kind::RULE_NEW);
        assert_eq!(line.object, format!("destination:{}", new[0].id.0));
        assert_eq!(line.params["name"], "Made by hand");
    }

    /// Sources the router now names go to a group with exactly those members:
    /// a new group the draft made for other members stays the draft's.
    #[tokio::test]
    async fn new_sources_skip_a_drafted_group_of_other_members() {
        let service = service();
        let d = fixed(&service).await;
        let guests = service
            .store()
            .write(move |repo| {
                let guests = repo.save_group_draft(None, "Guests".into(), members(&["guest"]))?;
                let groups = BTreeSet::from([GroupId(1), guests]);
                repo.save_routing(d, groups, vec![ExitId("vpn".into())], true, false)?;
                Ok(guests)
            })
            .await
            .unwrap();
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.sources = members(&["lan", "guest"]));

        look(&service, NOW).await;

        let model = model(&service).await;
        assert!(model.groups[&guests].applied.is_none(), "still a draft");
        let joined = &applied(&service, d).await.groups;
        assert!(!joined.contains(&guests), "{joined:?}");
        let group = model.groups[joined.iter().next().unwrap()]
            .effective()
            .unwrap();
        assert_eq!(group.members, members(&["lan", "guest"]));
    }

    #[tokio::test]
    async fn new_sources_take_a_new_group_another_draft_shares_without_moving_it() {
        let service = service();
        let d = fixed(&service).await;
        let other = service
            .store()
            .write(move |repo| {
                let mut destination = sites(&[]);
                destination.name = "Второй".into();
                destination.kind = DestinationKind::Addresses;
                destination.groups = BTreeSet::from([GroupId(1)]);
                destination.exits = vec![ExitId("vpn".into())];
                repo.save_destination_draft(None, destination, manual(&["192.0.2.20"]))
            })
            .await
            .unwrap();
        apply_all(&service).await;
        let guests = service
            .store()
            .write(move |repo| {
                let guests = repo.save_group_draft(None, "Guests".into(), members(&["guest"]))?;
                for id in [d, other] {
                    let groups = BTreeSet::from([guests]);
                    repo.save_routing(id, groups, vec![ExitId("vpn".into())], true, false)?;
                }
                Ok(guests)
            })
            .await
            .unwrap();
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.sources = members(&["guest"]));

        look(&service, NOW).await;

        assert_eq!(applied(&service, d).await.groups, BTreeSet::from([guests]));
        assert_eq!(
            applied(&service, other).await.groups,
            BTreeSet::from([GroupId(1)]),
            "the other destination still routes its applied sources"
        );
        assert_eq!(rule_of(&service, other).await.sources, members(&["lan"]));
        let plan = service.plan(NOW).await.unwrap();
        assert!(
            plan.iter()
                .any(|item| matches!(item.kind, PlanKind::UpdateRule(id, ..) if id == other)),
            "its move to the group waits for its own Apply: {plan:?}"
        );
        apply_all(&service).await;
        assert_eq!(rule_of(&service, other).await.sources, members(&["guest"]));
    }

    #[tokio::test]
    async fn the_ip_check_rule_is_not_imported() {
        let service = service();
        let d = fixed(&service).await;
        let mut check = rule_of(&service, d).await;
        check.id = None;
        check.name = CHECK_RULE.into();
        service.driver().create_rule(&check).await.unwrap();

        look(&service, NOW).await;

        assert_eq!(named(&service, CHECK_RULE).await, []);
        assert!(!kinds(&service).await.iter().any(|k| k == kind::RULE_NEW));
    }

    /// The applied destinations named `name`.
    async fn named(service: &TestService, name: &str) -> Vec<Destination> {
        model(service)
            .await
            .destinations
            .values()
            .filter_map(|e| e.stored.applied.clone())
            .filter(|d| d.name == name)
            .collect()
    }

    /// A rule made on the router from `d`'s rule, with `edit` on top.
    async fn made_from(
        service: &TestService,
        d: DestinationId,
        edit: impl FnOnce(&mut RouterRule),
    ) {
        let mut made = rule_of(service, d).await;
        made.id = None;
        edit(&mut made);
        service.driver().create_rule(&made).await.unwrap();
    }

    #[tokio::test]
    async fn a_rule_of_unknown_sources_is_imported_once() {
        let service = service();
        let d = fixed(&service).await;
        made_from(&service, d, |r| {
            r.name = "Unknown sources".into();
            r.sources = Members::Some {
                networks: Default::default(),
                devices: Default::default(),
            };
        })
        .await;

        look(&service, NOW).await;
        look(&service, NOW + 10).await;

        let found = named(&service, "Unknown sources").await;
        assert_eq!(found.len(), 1);
        assert!(found[0].read_only.is_some());
    }

    #[tokio::test]
    async fn a_rule_whose_sources_become_readable_takes_its_placeholder() {
        let service = service();
        let d = fixed(&service).await;
        made_from(&service, d, |r| {
            r.name = "Unknown sources".into();
            r.sources = Members::Some {
                networks: Default::default(),
                devices: Default::default(),
            };
        })
        .await;
        look(&service, NOW).await;
        let placeholder = named(&service, "Unknown sources").await.remove(0);
        let rule = service
            .driver()
            .state()
            .rules
            .into_iter()
            .find(|r| r.name == "Unknown sources")
            .and_then(|r| r.id)
            .unwrap();

        service
            .driver()
            .external_edit(&rule, |r| r.sources = members(&["lan"]));
        look(&service, NOW + 10).await;

        let found = named(&service, "Unknown sources").await;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, placeholder.id, "the same destination");
        assert_eq!(found[0].read_only, None);
        assert_eq!(
            found[0].groups,
            BTreeSet::from([GroupId(1)]),
            "joins the LAN group"
        );
        assert!(service.plan(NOW + 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_rule_named_like_a_linked_destination_is_imported() {
        let service = service();
        let d = fixed(&service).await;
        let name = rule_of(&service, d).await.name;
        made_from(&service, d, |r| r.exit = ExitId("wan".into())).await;

        look(&service, NOW).await;

        let model = model(&service).await;
        assert_eq!(
            model.destinations.len(),
            2,
            "the second rule is a destination too"
        );
        assert_eq!(rule_of(&service, d).await.name, name);
        assert_eq!(kinds(&service).await.last().unwrap(), kind::RULE_NEW);
    }

    /// A read-only rule of the guest network, imported into a group of its own.
    async fn read_only_guests(service: &TestService, d: DestinationId) -> GroupId {
        made_from(service, d, |r| {
            r.name = "Region".into();
            r.sources = members(&["guest"]);
            r.target = RuleTarget::Unsupported {
                summary: "region".into(),
            };
        })
        .await;
        look(service, NOW).await;
        let region = named(service, "Region").await.remove(0);
        assert!(region.read_only.is_some());
        *region.groups.iter().next().unwrap()
    }

    #[tokio::test]
    async fn a_new_rule_does_not_join_a_read_only_rules_group() {
        let service = service();
        let d = fixed(&service).await;
        let held = read_only_guests(&service, d).await;
        made_from(&service, d, |r| {
            r.name = "Guests".into();
            r.sources = members(&["guest"]);
        })
        .await;

        look(&service, NOW + 10).await;

        let guests = named(&service, "Guests").await.remove(0);
        assert_eq!(guests.groups.len(), 1);
        assert!(!guests.groups.contains(&held));
    }

    #[tokio::test]
    async fn new_sources_do_not_move_a_destination_into_a_read_only_rules_group() {
        let service = service();
        let d = fixed(&service).await;
        let held = read_only_guests(&service, d).await;
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.sources = members(&["guest"]));

        look(&service, NOW + 10).await;

        let groups = applied(&service, d).await.groups;
        assert_eq!(groups.len(), 1);
        assert!(!groups.contains(&held));
    }

    #[tokio::test]
    async fn new_sources_move_the_destination_to_a_group_of_its_own() {
        let service = service();
        let d = fixed(&service).await;
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.sources = members(&["guest"]));

        look(&service, NOW).await;

        let model = model(&service).await;
        let groups = &model.destinations[&d]
            .stored
            .applied
            .as_ref()
            .unwrap()
            .groups;
        assert_eq!(groups.len(), 1);
        let group = model.groups[groups.iter().next().unwrap()]
            .applied
            .as_ref()
            .unwrap();
        assert_eq!(group.name, "Group 1");
        assert_eq!(group.members, members(&["guest"]));
        let lan = model.groups[&GroupId(1)].applied.as_ref().unwrap();
        assert_eq!(
            lan.members,
            members(&["lan"]),
            "the shared group is left alone"
        );
        assert!(service.plan(NOW).await.unwrap().is_empty());
    }

    /// A tracked destination with its LAN rule written, and the router's list
    /// edited by hand after a first look.
    async fn hand_edit_entries(service: &TestService) -> usize {
        let journaled = kinds(service).await;
        journaled.iter().filter(|k| *k == kind::HAND_EDIT).count()
    }

    #[tokio::test]
    async fn a_second_hand_edit_of_the_list_is_journaled_again() {
        let service = service();
        let d = hand_edited(&service).await;
        look(&service, NOW + 10).await;
        assert_eq!(hand_edit_entries(&service).await, 1);

        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.kill_switch = !r.kill_switch);
        look(&service, NOW + 20).await;
        assert_eq!(hand_edit_entries(&service).await, 1, "the same list");

        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("198.51.100.9")],
                ports: Ports::default(),
            };
        });
        look(&service, NOW + 30).await;
        assert_eq!(hand_edit_entries(&service).await, 2, "another list");
    }

    #[tokio::test]
    async fn a_hand_edit_whose_entry_was_not_written_is_journaled_later() {
        let service = service();
        hand_edited(&service).await;
        let fail = |fail| service.store().write(move |repo| repo.fail_journal(fail));
        fail(true).await.unwrap();
        look(&service, NOW + 10).await;
        fail(false).await.unwrap();
        assert_eq!(hand_edit_entries(&service).await, 0);

        look(&service, NOW + 20).await;

        assert_eq!(hand_edit_entries(&service).await, 1);
    }

    async fn hand_edited(service: &TestService) -> DestinationId {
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
    async fn shown(service: &TestService, d: DestinationId) -> String {
        hand_edits(&model(service).await, &service.driver().state())
            .remove(&d)
            .expect("a hand edit")
            .revision
    }

    #[tokio::test]
    async fn a_hand_edit_of_tracked_addresses_waits_for_a_choice() {
        let service = service();
        let d = hand_edited(&service).await;

        look(&service, NOW + 10).await;
        look(&service, NOW + 20).await;

        assert_eq!(applied(&service, d).await.kind, DestinationKind::Domains);
        let state = service.driver().state();
        let edit = hand_edits(&model(&service).await, &state)
            .remove(&d)
            .expect("a hand edit");
        assert_eq!((edit.router_count, edit.tracked_count), (2, 1));
        assert_eq!(edit.added, ["203.0.113.9/32"]);
        assert_eq!(edit.removed, Vec::<String>::new());
        let journaled = kinds(&service).await;
        assert_eq!(
            journaled.iter().filter(|k| *k == kind::HAND_EDIT).count(),
            1
        );

        // Until the choice, a new version is not written over the router's list.
        answer(&service, &["192.0.2.2"]);
        refresh(&service, d, LATER).await;
        assert_eq!(
            targets(&rule_of(&service, d).await),
            set(&["192.0.2.1", "203.0.113.9"])
        );
    }

    #[tokio::test]
    async fn keeping_a_hand_edit_makes_a_fixed_list_and_leaves_the_router() {
        let service = service();
        let d = hand_edited(&service).await;
        let writes = service.driver().write_attempts();
        let revision = shown(&service, d).await;

        service
            .keep_hand_edit(d, revision.clone(), NOW + 10)
            .await
            .unwrap();

        let model = model(&service).await;
        let entry = &model.destinations[&d];
        let destination = entry.stored.applied.as_ref().unwrap();
        assert_eq!(destination.kind, DestinationKind::Addresses);
        assert!(destination.domains.is_empty());
        let values: BTreeSet<_> = entry
            .applied_addresses
            .iter()
            .map(|e| e.value.clone())
            .collect();
        assert_eq!(values, set(&["192.0.2.1", "203.0.113.9"]));
        let known = entry
            .applied_addresses
            .iter()
            .find(|e| e.value == value("192.0.2.1"))
            .unwrap();
        assert!(
            matches!(known.origin, Origin::Domain(_)),
            "a resolved address keeps its domain"
        );
        assert_eq!(service.driver().write_attempts(), writes);
        assert!(service.plan(NOW + 10).await.unwrap().is_empty());
        assert!(hand_edits(&model, &service.driver().state()).is_empty());
        assert!(matches!(
            service.keep_hand_edit(d, revision, NOW + 20).await,
            Err(CoreError::NoHandEdit)
        ));
    }

    #[tokio::test]
    async fn keeping_a_hand_edit_keeps_the_note_of_a_typed_address() {
        let service = service();
        let mut typed = manual(&["192.0.2.1"]);
        typed[0].comment = "mine".into();
        let (d, _) = setup(&service, typed, &["lan"]).await;
        answer(&service, &["192.0.2.1"]);
        refresh(&service, d, NOW).await;
        apply_all(&service).await;
        look(&service, NOW).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.1"), value("203.0.113.9")],
                ports: Ports::default(),
            };
        });
        let revision = shown(&service, d).await;

        service.keep_hand_edit(d, revision, NOW + 10).await.unwrap();

        let model = model(&service).await;
        let kept = model.destinations[&d]
            .applied_addresses
            .iter()
            .find(|e| e.value == value("192.0.2.1"))
            .unwrap()
            .clone();
        assert_eq!(kept.comment, "mine");
        assert_eq!(kept.origin, Origin::Manual);
    }

    #[tokio::test]
    async fn restoring_tracking_writes_the_tracked_addresses_back() {
        let service = service();
        let d = hand_edited(&service).await;
        let revision = shown(&service, d).await;

        service
            .restore_tracking(d, revision, NOW + 10)
            .await
            .unwrap();

        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
        assert_eq!(applied(&service, d).await.kind, DestinationKind::Domains);
        assert!(hand_edits(&model(&service).await, &service.driver().state()).is_empty());
        assert_eq!(
            kinds(&service).await.last().unwrap(),
            kind::HAND_EDIT_RESTORED
        );
    }

    #[tokio::test]
    async fn restoring_tracking_does_not_wait_for_a_draft() {
        let service = service();
        let d = hand_edited(&service).await;
        // A draft of other domains: its apply waits for the choice.
        answer(&service, &["198.51.100.4"]);
        service
            .store()
            .write(move |repo| {
                let mut draft = repo
                    .destinations()?
                    .into_iter()
                    .find_map(|s| s.applied.filter(|x| x.id == d))
                    .unwrap();
                draft.domains = vec!["other.example".into()];
                repo.save_destination_draft(Some(d), draft, Vec::new())?;
                Ok(())
            })
            .await
            .unwrap();
        let revision = shown(&service, d).await;

        service
            .restore_tracking(d, revision, NOW + 10)
            .await
            .unwrap();

        assert_eq!(targets(&rule_of(&service, d).await), set(&["192.0.2.1"]));
        let model = model(&service).await;
        assert!(
            model.destinations[&d].stored.draft.is_some(),
            "the draft stays"
        );
        assert!(hand_edits(&model, &service.driver().state()).is_empty());
    }

    #[tokio::test]
    async fn restoring_tracking_puts_back_only_the_addresses() {
        let service = service();
        let d = hand_edited(&service).await;
        let rule = rule_id(&service, d).await;
        let web = Ports::new(vec![PortSpec::One(443)]).unwrap();
        service.driver().external_edit(&rule, |r| {
            if let RuleTarget::Addresses { ports, .. } = &mut r.target {
                *ports = web.clone();
            }
            r.name = "Renamed by hand".into();
        });
        let revision = shown(&service, d).await;

        service
            .restore_tracking(d, revision, NOW + 10)
            .await
            .unwrap();

        let rule = rule_of(&service, d).await;
        assert_eq!(targets(&rule), set(&["192.0.2.1"]));
        assert!(matches!(&rule.target, RuleTarget::Addresses { ports, .. } if *ports == web));
        assert_eq!(rule.name, "Renamed by hand");
    }

    #[tokio::test]
    async fn a_refused_write_of_the_tracked_addresses_keeps_its_class() {
        let service = service();
        let d = hand_edited(&service).await;
        let revision = shown(&service, d).await;
        let down = DriverError::Unavailable("down".into());
        service.driver().fail_next(FakeOp::Update, down.clone());

        let result = service.restore_tracking(d, revision, NOW + 10).await;

        assert!(
            matches!(&result, Err(CoreError::Driver(e)) if *e == down),
            "{result:?}"
        );
        assert!(!hand_edits(&model(&service).await, &service.driver().state()).is_empty());
    }

    #[tokio::test]
    async fn a_rule_gone_before_the_tracked_addresses_go_back_is_a_conflict() {
        let service = service();
        let d = hand_edited(&service).await;
        let revision = shown(&service, d).await;
        let rule = rule_id(&service, d).await;
        // Gone between the choice's look and the sync's.
        service.driver().external_delete_after_next_read(&rule);

        let result = service.restore_tracking(d, revision, NOW + 10).await;

        assert!(
            matches!(result, Err(CoreError::Driver(DriverError::Conflict))),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn a_choice_about_an_older_tracked_version_is_a_conflict() {
        let service = service();
        let d = hand_edited(&service).await;
        let seen = shown(&service, d).await;
        // A new answer becomes Current; the router keeps the hand edit.
        answer(&service, &["192.0.2.2"]);
        refresh(&service, d, LATER).await;
        let writes = service.driver().write_attempts();

        let result = service.restore_tracking(d, seen, LATER).await;

        assert!(matches!(
            result,
            Err(CoreError::Driver(DriverError::Conflict))
        ));
        assert_eq!(service.driver().write_attempts(), writes);
        let edit = hand_edits(&model(&service).await, &service.driver().state())
            .remove(&d)
            .expect("still waiting");
        assert_eq!(
            edit.tracked_count, 1,
            "the notice now shows the new version"
        );
    }

    #[tokio::test]
    async fn a_refused_choice_lets_the_model_show_the_router_anew() {
        let service = service();
        let d = hand_edited(&service).await;
        let seen = shown(&service, d).await;
        let rule = rule_id(&service, d).await;
        let cached = service.state(LATER).await.unwrap();
        service
            .driver()
            .external_edit(&rule, |r| r.name = "Moved".into());

        assert!(
            service
                .keep_hand_edit(d, seen.clone(), LATER)
                .await
                .is_err()
        );
        let after_keep = service.state(LATER).await.unwrap();
        assert_ne!(after_keep, cached, "Keep's refusal drops the cached look");

        service
            .driver()
            .external_edit(&rule, |r| r.name = "Moved again".into());
        assert!(service.restore_tracking(d, seen, LATER).await.is_err());
        assert_ne!(service.state(LATER).await.unwrap(), after_keep);
    }

    #[tokio::test]
    async fn a_choice_about_an_older_look_of_the_rule_is_a_conflict() {
        let service = service();
        let d = hand_edited(&service).await;
        let seen = shown(&service, d).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.1"), value("198.51.100.7")],
                ports: Ports::default(),
            };
        });
        let writes = service.driver().write_attempts();

        for result in [
            service.keep_hand_edit(d, seen.clone(), NOW + 10).await,
            service.restore_tracking(d, seen, NOW + 10).await,
        ] {
            assert!(matches!(
                result,
                Err(CoreError::Driver(DriverError::Conflict))
            ));
        }

        assert_eq!(service.driver().write_attempts(), writes);
        assert_eq!(applied(&service, d).await.kind, DestinationKind::Domains);
        assert_eq!(
            targets(&rule_of(&service, d).await),
            set(&["192.0.2.1", "198.51.100.7"])
        );
    }

    #[tokio::test]
    async fn router_addresses_equal_to_the_tracked_ones_are_no_hand_edit() {
        let service = service();
        let (d, _, _) = applied_once(&service).await;
        // The tracked list moves on, and its sync fails.
        service
            .driver()
            .fail_next(FakeOp::Update, DriverError::Unavailable("down".into()));
        answer(&service, &["192.0.2.2"]);
        refresh(&service, d, LATER).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_edit(&rule, |r| {
            r.target = RuleTarget::Addresses {
                values: vec![value("192.0.2.2")],
                ports: Ports::default(),
            };
        });

        assert!(hand_edits(&model(&service).await, &service.driver().state()).is_empty());
    }

    #[tokio::test]
    async fn an_unrelated_draft_does_not_write_over_a_hand_edit() {
        let service = service();
        let d = hand_edited(&service).await;
        let mut draft = applied(&service, d).await;
        draft.name = "Renamed".into();
        service
            .store()
            .write(move |repo| repo.save_destination_draft(Some(d), draft, Vec::new()))
            .await
            .unwrap();

        let plan = service.plan(LATER).await.unwrap();
        let item = plan.iter().find(|i| i.affects == [d]).expect("an update");
        assert!(item.blocked.contains(&Reason::HandEdit), "{item:?}");
        service.apply(&BTreeSet::new(), LATER).await.unwrap();

        assert_eq!(
            targets(&rule_of(&service, d).await),
            set(&["192.0.2.1", "203.0.113.9"]),
            "the router's list stands"
        );
    }

    #[tokio::test]
    async fn a_sync_tells_a_hand_edit_from_another_router_change() {
        let service = service();
        let d = hand_edited(&service).await;
        answer(&service, &["192.0.2.2"]);
        refresh(&service, d, LATER).await;
        let report = service.sync_destination(d, LATER).await.unwrap();
        assert_eq!(
            report.items,
            [(d, ItemResult::Skipped(vec![Reason::HandEdit]))]
        );

        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.target = RuleTarget::Everything);
        let report = service.sync_destination(d, LATER).await.unwrap();
        assert_eq!(
            report.items,
            [(d, ItemResult::Skipped(vec![Reason::ChangedOnRouter]))]
        );
    }

    #[tokio::test]
    async fn a_draft_of_other_domains_does_not_hide_a_hand_edit() {
        let service = service();
        let d = hand_edited(&service).await;
        let mut draft = applied(&service, d).await;
        draft.domains = vec!["other.example".into()];
        service
            .store()
            .write(move |repo| repo.save_destination_draft(Some(d), draft, Vec::new()))
            .await
            .unwrap();

        let edits = hand_edits(&model(&service).await, &service.driver().state());

        assert!(edits.contains_key(&d), "the router still holds the edit");
    }

    #[tokio::test]
    async fn a_draft_the_hand_edit_already_matches_keeps_syncing() {
        let service = service();
        let d = hand_edited(&service).await;
        // New domains that resolve to exactly the router's list.
        answer_for(&service, "other.example", &["192.0.2.1", "203.0.113.9"]);
        let mut draft = applied(&service, d).await;
        draft.domains = vec!["other.example".into()];
        service
            .store()
            .write(move |repo| repo.save_destination_draft(Some(d), draft, Vec::new()))
            .await
            .unwrap();
        refresh(&service, d, LATER).await;
        let writes = service.driver().write_attempts();
        service.plan(LATER).await.unwrap();
        let report = service.apply(&BTreeSet::new(), LATER).await.unwrap();
        assert!(
            report.items.iter().all(|(_, r)| *r == ItemResult::Applied),
            "{report:?}"
        );
        assert_eq!(
            service.driver().write_attempts(),
            writes,
            "the router already matches"
        );

        // The next answer of the new domains reaches the router on its own.
        answer_for(&service, "other.example", &["192.0.2.1", "198.51.100.4"]);
        refresh(&service, d, LATER + 1000).await;

        assert_eq!(
            targets(&rule_of(&service, d).await),
            set(&["192.0.2.1", "198.51.100.4"])
        );
    }

    #[tokio::test]
    async fn a_failover_pass_that_moves_no_rule_leaves_the_look_valid() {
        let service = service();
        let d = fixed(&service).await;
        service
            .store()
            .write(move |repo| {
                repo.save_routing(
                    d,
                    BTreeSet::from([GroupId(1)]),
                    vec![ExitId("vpn".into()), ExitId("wan".into())],
                    true,
                    false,
                )
            })
            .await
            .unwrap();
        apply_all(&service).await;
        let rule = rule_id(&service, d).await;
        service
            .driver()
            .external_edit(&rule, |r| r.name = "Office".into());

        let state = service.observe(NOW).await.expect("router read");
        service.failover(NOW, &state).await;
        service.note_drift(NOW, &state).await;

        assert_eq!(applied(&service, d).await.name, "Office");
    }

    #[tokio::test]
    async fn a_miss_in_a_read_a_write_overtook_does_not_count() {
        let service = service();
        let d = fixed(&service).await;
        let rule = rule_id(&service, d).await;
        service.driver().external_delete(&rule);

        let stale = service.observe(NOW).await.expect("router read");
        drop(service.lock_write().await);
        service.note_drift(NOW, &stale).await;
        look(&service, NOW + 10).await;
        assert!(applied(&service, d).await.enabled, "one valid miss so far");

        look(&service, NOW + 20).await;
        assert!(!applied(&service, d).await.enabled);
    }

    #[tokio::test]
    async fn a_hand_edit_in_a_read_a_write_overtook_is_not_journaled() {
        let service = service();
        hand_edited(&service).await;

        let stale = service.observe(NOW + 10).await.expect("router read");
        drop(service.lock_write().await);
        service.note_drift(NOW + 10, &stale).await;
        assert!(!kinds(&service).await.iter().any(|k| k == kind::HAND_EDIT));

        look(&service, NOW + 20).await;
        assert!(kinds(&service).await.iter().any(|k| k == kind::HAND_EDIT));
    }

    #[test]
    fn a_suffixed_rule_name_is_still_the_destination_s() {
        assert!(same_name("Office (2)", "Office"));
        assert!(same_name("Office", "Office"));
        assert!(!same_name("Office (x)", "Office"));
        assert!(!same_name("Home", "Office"));
    }
}
