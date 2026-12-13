//! Apply plan: what the router needs so that it matches the drafts.
//!
//! Pure: reads an [`EffectiveModel`] and a [`RouterState`], performs no IO.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::{
    reason::Reason,
    source::{SourceConfig, aggregate},
};
use crate::{
    driver::{Capabilities, ExitStatus, RouterRule, RouterState, RuleTarget},
    model::{
        AddressEntry, AddressValue, Destination, DestinationId, DestinationKind, ExitId, Group,
        GroupId, Members, Resolution, RuleId,
    },
    store::{Draft, Entity, Repo, StoreError, Stored},
};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DestinationEntry {
    #[serde(flatten)]
    pub stored: Stored<Destination>,
    /// Draft address list when one exists, else the applied one.
    pub addresses: Vec<AddressEntry>,
    pub applied_addresses: Vec<AddressEntry>,
    /// `Domains`/`List`: the Current version of the effective config (D3).
    #[serde(skip)]
    pub resolved: Option<Resolution>,
    /// The Current version of the applied config: `resolved` unless a draft
    /// changes the config. It tells what a sync would write now.
    #[serde(skip)]
    pub applied_resolved: Option<Resolution>,
    /// The router rule the destination writes, once there is one.
    pub rule_id: Option<RuleId>,
    /// The version the destination's rule was last written with.
    #[serde(skip)]
    pub synced: Option<Resolution>,
    /// The exit the rule was last written with.
    pub active_exit: Option<ExitId>,
}

/// The model with drafts laid over the applied state, as the plan needs it.
/// Entities whose draft deletes them stay in the maps (`Draft::Delete`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EffectiveModel {
    pub groups: BTreeMap<GroupId, Stored<Group>>,
    pub destinations: BTreeMap<DestinationId, DestinationEntry>,
}

impl EffectiveModel {
    /// The display name of a plan item (`destination:<id>` / `group:<id>`).
    pub fn name_of(&self, item: &str) -> Option<String> {
        let (kind, id) = item.split_once(':')?;
        let id: i64 = id.parse().ok()?;
        match kind {
            "destination" => {
                let stored = &self.destinations.get(&DestinationId(id))?.stored;
                Some(stored.applied.as_ref().or(stored.effective())?.name.clone())
            }
            "group" => {
                let stored = self.groups.get(&GroupId(id))?;
                Some(stored.applied.as_ref().or(stored.effective())?.name.clone())
            }
            _ => None,
        }
    }

    pub fn load(repo: &Repo) -> Result<EffectiveModel, StoreError> {
        let mut model = EffectiveModel::default();
        for stored in repo.groups()? {
            if let Some(id) = current(&stored).map(|g| g.id) {
                model.groups.insert(id, stored);
            }
        }
        for stored in repo.destinations()? {
            if let Some(destination) = current(&stored) {
                let id = destination.id;
                let hash = SourceConfig::of(destination).map(|c| c.hash());
                let resolved = match &hash {
                    Some(hash) => repo.current_resolution(id, hash)?,
                    None => None,
                };
                let applied_hash = stored
                    .applied
                    .as_ref()
                    .and_then(SourceConfig::of)
                    .map(|c| c.hash());
                let applied_resolved = match applied_hash {
                    Some(applied) if Some(&applied) == hash.as_ref() => resolved.clone(),
                    Some(applied) => repo.current_resolution(id, &applied)?,
                    None => None,
                };
                let synced = match repo.destination_synced(id)? {
                    Some(version) => repo.resolution(version)?,
                    None => None,
                };
                let entry = DestinationEntry {
                    addresses: repo.addresses(id)?,
                    applied_addresses: repo.applied_addresses(id)?,
                    resolved,
                    applied_resolved,
                    rule_id: repo.destination_rule(id)?,
                    synced,
                    active_exit: repo.active_exit(id)?,
                    stored,
                };
                model.destinations.insert(id, entry);
            }
        }
        Ok(model)
    }

    /// The model as the last applies and syncs left it: no drafts, and no
    /// entity that was never applied. Rules are built from the synced
    /// version ([`Version::Synced`]).
    pub(super) fn applied_only(&self) -> EffectiveModel {
        let groups = self
            .groups
            .iter()
            .filter_map(|(&id, stored)| Some((id, without_draft(stored)?)))
            .collect();
        let destinations = self
            .destinations
            .iter()
            .filter_map(|(&id, entry)| {
                let entry = DestinationEntry {
                    stored: without_draft(&entry.stored)?,
                    addresses: entry.applied_addresses.clone(),
                    resolved: None,
                    applied_resolved: None,
                    ..entry.clone()
                };
                Some((id, entry))
            })
            .collect();
        EffectiveModel {
            groups,
            destinations,
        }
    }
}

fn without_draft<T: Clone>(stored: &Stored<T>) -> Option<Stored<T>> {
    Some(Stored {
        applied: Some(stored.applied.clone()?),
        draft: None,
    })
}

/// The effective value, or the applied one when the draft deletes the entity.
fn current<T>(stored: &Stored<T>) -> Option<&T> {
    stored.effective().or(stored.applied.as_ref())
}

fn is_deleted<T>(stored: &Stored<T>) -> bool {
    matches!(stored.draft, Some(Draft::Delete))
}

/// Whether the applied value or the Upsert draft of a destination matches `pick`.
pub fn applied_or_draft(stored: &Stored<Destination>, pick: impl Fn(&Destination) -> bool) -> bool {
    [stored.applied.as_ref(), stored.effective()]
        .into_iter()
        .flatten()
        .any(pick)
}

/// A destination with groups and exits: one that has a router rule.
fn routed(destination: &Destination) -> bool {
    !destination.groups.is_empty() && !destination.exits.is_empty()
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlanKind {
    LocalOnly(Entity),
    LocalSettings,
    CreateRule(DestinationId, RouterRule),
    /// The last field is the router revision the update expects.
    UpdateRule(DestinationId, RuleId, RouterRule, String),
    /// The last field is the router revision the delete expects.
    DeleteRule(DestinationId, RuleId, String),
    /// The router already has the destination's rule, linked to no
    /// destination: only its id is stored, nothing is written to the router.
    LinkRule(DestinationId, RuleId),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanItem {
    /// `destination:<id>` or `group:<id>`.
    pub id: String,
    pub kind: PlanKind,
    pub title: String,
    /// Rule items and local destination items: that destination. Local group
    /// items: the destinations that use the group before or after the drafts,
    /// including ones being deleted; the group is promoted only after them.
    pub affects: Vec<DestinationId>,
    /// Why the item cannot be applied as is; still shown in the plan. Empty
    /// when it can.
    pub blocked: Vec<Reason>,
    /// The only blocker is the delete confirmation: the item may be applied
    /// once the user confirms it.
    pub needs_confirmation: bool,
    /// Rule items: the router rule's name; for a delete, as the router has it.
    pub rule_name: Option<String>,
    /// A create of a rule the destination was linked to but the router no longer has.
    pub recreate: bool,
}

/// Sources of a rule over `groups`: every device when any group is all
/// devices, else the union of their networks and devices.
pub fn sources_of(groups: &[&Group]) -> Members {
    let (mut networks, mut devices) = (BTreeSet::new(), BTreeSet::new());
    for group in groups {
        match &group.members {
            Members::All => return Members::All,
            Members::Some {
                networks: n,
                devices: d,
            } => {
                networks.extend(n.iter().cloned());
                devices.extend(d.iter().cloned());
            }
        }
    }
    Members::Some { networks, devices }
}

/// The exit the destination's rule should carry (M3): the only one; of
/// several, the live rule's exit while it is in the list and connected, else
/// the first connected one, else the first. `None` without exits.
pub fn desired_exit(
    destination: &Destination,
    live: Option<&RouterRule>,
    state: &RouterState,
) -> Option<ExitId> {
    let exits = &destination.exits;
    if exits.len() < 2 {
        return exits.first().cloned();
    }
    let connected = |id: &ExitId| {
        state
            .exits
            .iter()
            .any(|e| e.id == *id && e.status == ExitStatus::Connected)
    };
    live.map(|rule| &rule.exit)
        .filter(|exit| exits.contains(exit) && connected(exit))
        .or_else(|| exits.iter().find(|exit| connected(exit)))
        .or(exits.first())
        .cloned()
}

/// The router rule a destination asks for on `exit`. `id` is `None` and
/// `revision` empty. `addresses` is the destination's own list; a `Domains` or
/// `List` destination adds the `resolved` version to it. An empty address
/// list is an error, never `RuleTarget::Everything`.
pub fn desired_rule(
    destination: &Destination,
    groups: &[&Group],
    addresses: &[AddressEntry],
    resolved: Option<&Resolution>,
    exit: &ExitId,
) -> Result<RouterRule, Reason> {
    let target = target_of(destination, addresses, resolved)?;
    Ok(rule_with(destination, groups, target, exit))
}

/// A hand edit of a tracked list on the router: the live rule's addresses are
/// unlike both the version UniFork wrote and the Current version of the
/// applied config. Gives the live and the tracked addresses and the version
/// tracked. Such a rule waits for the user to keep the router's list or to
/// restore tracking; nothing else writes over it.
pub(super) fn hand_edit<'a>(
    entry: &'a DestinationEntry,
    live: &'a RouterRule,
) -> Option<(&'a [AddressValue], Vec<AddressValue>, &'a Resolution)> {
    let destination = entry.stored.applied.as_ref()?;
    if !matches!(
        destination.kind,
        DestinationKind::Domains | DestinationKind::List
    ) {
        return None;
    }
    let RuleTarget::Addresses { values, .. } = &live.target else {
        return None;
    };
    // Only versions of the applied config tell what UniFork wrote and would
    // write; a draft of another config waits for its apply.
    let hash = SourceConfig::of(destination).map(|c| c.hash());
    let of_config = |v: &&Resolution| Some(&v.config_hash) == hash.as_ref();
    let synced = entry.synced.as_ref().filter(of_config)?;
    let current = entry.applied_resolved.as_ref().filter(of_config)?;
    let addresses = |version: &Resolution| match target_of(
        destination,
        &entry.applied_addresses,
        Some(version),
    ) {
        Ok(RuleTarget::Addresses { values, .. }) => Some(values),
        _ => None,
    };
    let (written, tracked) = (addresses(synced)?, addresses(current)?);
    let set = |v: &[AddressValue]| v.iter().cloned().collect::<BTreeSet<_>>();
    let live_set = set(values);
    // Equal to the Current version: the sync only has to note it.
    if live_set == set(&written) || live_set == set(&tracked) {
        return None;
    }
    Some((values, tracked, current))
}

pub(super) fn target_of(
    destination: &Destination,
    addresses: &[AddressEntry],
    resolved: Option<&Resolution>,
) -> Result<RuleTarget, Reason> {
    if destination.read_only.is_some() {
        return Err(Reason::ReadOnly);
    }
    let ports = destination.ports.clone();
    match destination.kind {
        DestinationKind::Domains | DestinationKind::List => {
            let resolved = resolved.ok_or(Reason::NotResolved)?;
            let all = addresses.iter().chain(&resolved.entries);
            let values = aggregate(all.map(|e| e.value.clone()).collect());
            if values.is_empty() {
                return Err(Reason::NotResolved);
            }
            Ok(RuleTarget::Addresses { values, ports })
        }
        DestinationKind::Addresses if addresses.is_empty() => Err(Reason::NoAddresses),
        DestinationKind::Addresses => Ok(RuleTarget::Addresses {
            values: addresses.iter().map(|e| e.value.clone()).collect(),
            ports,
        }),
        DestinationKind::RouterDomains if destination.domains.is_empty() => Err(Reason::NoDomains),
        DestinationKind::RouterDomains => Ok(RuleTarget::RouterDomains {
            domains: destination.domains.clone(),
            ports,
        }),
        DestinationKind::Everything => Ok(RuleTarget::Everything),
    }
}

pub(super) fn rule_with(
    destination: &Destination,
    groups: &[&Group],
    target: RuleTarget,
    exit: &ExitId,
) -> RouterRule {
    RouterRule {
        id: None,
        name: destination.name.clone(),
        enabled: destination.enabled,
        kill_switch: destination.kill_switch,
        sources: sources_of(groups),
        target,
        exit: exit.clone(),
        revision: String::new(),
    }
}

/// Compares what UniFork manages; `id` and `revision` are ignored, and so is
/// the target unless `with_target`.
fn same_rule(a: &RouterRule, b: &RouterRule, with_target: bool) -> bool {
    a.name == b.name && same_routing(a, b) && (!with_target || same_target(a, b))
}

/// The rules route the same traffic the same way: names, ids and revisions aside.
pub(super) fn same_effect(a: &RouterRule, b: &RouterRule) -> bool {
    same_routing(a, b) && same_target(a, b)
}

fn same_routing(a: &RouterRule, b: &RouterRule) -> bool {
    a.enabled == b.enabled
        && a.kill_switch == b.kill_switch
        && a.sources == b.sources
        && a.exit == b.exit
}

fn same_target(a: &RouterRule, b: &RouterRule) -> bool {
    normalized(&a.target) == normalized(&b.target)
}

/// Order of addresses and domains carries no meaning on the router.
pub(super) fn normalized(target: &RuleTarget) -> RuleTarget {
    let mut target = target.clone();
    match &mut target {
        RuleTarget::Addresses { values, .. } => {
            values.sort();
            values.dedup();
        }
        RuleTarget::RouterDomains { domains, .. } => {
            domains.sort();
            domains.dedup();
        }
        RuleTarget::Everything | RuleTarget::Unsupported { .. } => {}
    }
    target
}

/// Why the router cannot take `target`: more addresses than one rule holds.
pub(super) fn over_limit(target: &RuleTarget, caps: &Capabilities) -> Option<Reason> {
    match target {
        RuleTarget::Addresses { values, .. } if values.len() > caps.max_addresses => {
            Some(Reason::TooManyAddresses {
                count: values.len(),
                max: caps.max_addresses,
            })
        }
        _ => None,
    }
}

/// Rule name per routed destination, over all destinations by id: the
/// destination name, then " (2)", " (3)"… for clashes between destinations
/// only (R18).
pub(super) fn rule_names(model: &EffectiveModel) -> BTreeMap<DestinationId, String> {
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut names = BTreeMap::new();
    for (&id, entry) in &model.destinations {
        let Some(destination) = entry.stored.effective().filter(|d| routed(d)) else {
            continue;
        };
        let base = &destination.name;
        let mut name = base.clone();
        let mut n = 2;
        while used.contains(&name) {
            name = format!("{base} ({n})");
            n += 1;
        }
        used.insert(name.clone());
        names.insert(id, name);
    }
    names
}

/// The router rule named `name` that no destination links to, if any.
fn unlinked_rule<'a>(
    model: &EffectiveModel,
    state: &'a RouterState,
    name: &str,
) -> Option<&'a RouterRule> {
    let linked: BTreeSet<&RuleId> = model
        .destinations
        .values()
        .filter_map(|d| d.rule_id.as_ref())
        .collect();
    state
        .rules
        .iter()
        .filter(|r| r.id.as_ref().is_none_or(|id| !linked.contains(id)))
        .find(|r| r.name == name)
}

/// A destination is compared with the router only when it or one of its
/// groups, before or after its draft, has a draft.
pub(super) fn is_dirty(model: &EffectiveModel, entry: &DestinationEntry) -> bool {
    entry.stored.draft.is_some()
        || model.groups.iter().any(|(&id, group)| {
            group.draft.is_some() && applied_or_draft(&entry.stored, |d| d.groups.contains(&id))
        })
}

/// Which address version a destination's rule is built from.
#[derive(Debug, Clone, Copy)]
enum Version<'a> {
    /// The destination's Current version: what the router should get.
    Current,
    /// The destination's synced version: what the router got last.
    Synced,
    /// The synced version on this exit instead of the desired one: the
    /// applied state as a VPN switch leaves it.
    SyncedOn(&'a ExitId),
}

/// Whether the destination's live rule is its applied state in all but the
/// exit: addresses from the synced version, the exit the live rule has. A
/// destination never applied, or without a live rule, does not match.
pub fn matches_applied(
    model: &EffectiveModel,
    state: &RouterState,
    caps: &Capabilities,
    id: DestinationId,
) -> bool {
    let applied = model.applied_only();
    let Some(entry) = applied.destinations.get(&id) else {
        return false;
    };
    let Some(live) = live_rule(entry, state) else {
        return false;
    };
    let names = rule_names(&applied);
    let version = Version::SyncedOn(&live.exit);
    destination_item(&applied, state, caps, &names, id, entry, version).is_none()
}

/// The router rule the destination is linked to, if the router has it.
pub(super) fn live_rule<'a>(
    entry: &DestinationEntry,
    state: &'a RouterState,
) -> Option<&'a RouterRule> {
    let rule_id = entry.rule_id.as_ref()?;
    state.rules.iter().find(|r| r.id.as_ref() == Some(rule_id))
}

/// R19: destinations the drafts touch whose router rule already carries the
/// drafts: it no longer matches the applied state and matches the effective
/// one, as after an apply that went through only in part. An applied
/// destination whose group was never applied counts too. Dropping the drafts
/// would leave these out of step with the router. A rule that matches
/// neither, like an imported one whose name clashes with another
/// destination's, was never written by an apply and does not count.
pub fn diverged_from_applied(
    effective: &EffectiveModel,
    state: &RouterState,
    caps: &Capabilities,
) -> Vec<DestinationId> {
    let applied = effective.applied_only();
    let applied_names = rule_names(&applied);
    let names = rule_names(effective);
    effective
        .destinations
        .iter()
        .filter(|(_, entry)| is_dirty(effective, entry))
        .filter(|&(&id, entry)| {
            let Some(applied_entry) = applied.destinations.get(&id) else {
                return false;
            };
            let left_applied = destination_item(
                &applied,
                state,
                caps,
                &applied_names,
                id,
                applied_entry,
                Version::Synced,
            )
            .is_some();
            let carries_drafts =
                destination_item(effective, state, caps, &names, id, entry, Version::Current)
                    .is_none();
            left_applied && carries_drafts
        })
        .map(|(&id, _)| id)
        .collect()
}

/// Items in order: deletes, updates, creates, then local-only drafts of
/// groups, then of destinations.
///
/// A group draft gets a local item when none of its destinations is written;
/// a group delete always gets one, listing in `affects` every destination
/// that still uses the group. A destination draft that needs no router write
/// gets a local item.
pub fn build_plan(
    effective: &EffectiveModel,
    state: &RouterState,
    caps: &Capabilities,
) -> Vec<PlanItem> {
    let names = rule_names(effective);
    let (mut deletes, mut updates, mut creates, mut local_destinations) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (&id, entry) in &effective.destinations {
        if !is_dirty(effective, entry) {
            continue;
        }
        match destination_item(effective, state, caps, &names, id, entry, Version::Current) {
            Some(item) => match item.kind {
                PlanKind::DeleteRule(..) => deletes.push(item),
                PlanKind::UpdateRule(..) => updates.push(item),
                PlanKind::CreateRule(..) | PlanKind::LinkRule(..) => creates.push(item),
                PlanKind::LocalOnly(_) => local_destinations.push(item),
                PlanKind::LocalSettings => unreachable!("not a destination item"),
            },
            None if entry.stored.draft.is_some() => {
                local_destinations.push(local_destination(id, entry));
            }
            None => {}
        }
    }

    let written: BTreeSet<DestinationId> = deletes
        .iter()
        .chain(&updates)
        .chain(&creates)
        .flat_map(|item| item.affects.iter().copied())
        .collect();

    let mut local_groups = Vec::new();
    for (&id, stored) in &effective.groups {
        let Some(group) = current(stored).filter(|_| stored.draft.is_some()) else {
            continue;
        };
        let affects: Vec<DestinationId> = effective
            .destinations
            .iter()
            .filter(|(_, entry)| applied_or_draft(&entry.stored, |d| d.groups.contains(&id)))
            .map(|(&d, _)| d)
            .collect();
        if !is_deleted(stored) && affects.iter().any(|d| written.contains(d)) {
            continue;
        }
        let title = if is_deleted(stored) {
            format!("Delete group \"{}\" (UniFork only)", group.name)
        } else {
            format!("Group \"{}\" (UniFork only)", group.name)
        };
        local_groups.push(PlanItem {
            id: format!("group:{}", id.0),
            kind: PlanKind::LocalOnly(Entity::Group(id)),
            title,
            affects,
            blocked: Vec::new(),
            needs_confirmation: false,
            rule_name: None,
            recreate: false,
        });
    }

    let mut plan = deletes;
    plan.extend(updates);
    plan.extend(creates);
    plan.extend(local_groups);
    plan.extend(local_destinations);
    plan
}

fn destination_key(id: DestinationId) -> String {
    format!("destination:{}", id.0)
}

fn local_destination(id: DestinationId, entry: &DestinationEntry) -> PlanItem {
    let name = current(&entry.stored).map_or_else(|| format!("#{}", id.0), |d| d.name.clone());
    let title = if is_deleted(&entry.stored) {
        format!("Delete destination \"{name}\" (UniFork only)")
    } else {
        format!("Destination \"{name}\" (UniFork only)")
    };
    PlanItem {
        id: destination_key(id),
        kind: PlanKind::LocalOnly(Entity::Destination(id)),
        title,
        affects: vec![id],
        blocked: Vec::new(),
        needs_confirmation: false,
        rule_name: None,
        recreate: false,
    }
}

/// The router write a dirty destination needs, or `None` when the router
/// already matches.
fn destination_item(
    model: &EffectiveModel,
    state: &RouterState,
    caps: &Capabilities,
    names: &BTreeMap<DestinationId, String>,
    id: DestinationId,
    entry: &DestinationEntry,
    version: Version,
) -> Option<PlanItem> {
    let live = live_rule(entry, state);

    let routing = entry.stored.effective().and_then(|destination| {
        let groups: Vec<&Group> = destination
            .groups
            .iter()
            .filter_map(|g| model.groups.get(g)?.effective())
            .collect();
        // Groups resolve on the live plan path: M2/M5 refuse to delete a group in
        // use. Discard's `diverged_from_applied` plans a model with never-applied
        // group drafts dropped, where an applied destination may name one, so
        // unresolvable groups are skipped.
        let exit = match version {
            Version::SyncedOn(exit) => Some(exit.clone()),
            Version::Current | Version::Synced => desired_exit(destination, live, state),
        }?;
        (!groups.is_empty()).then_some((destination, groups, exit))
    });
    let Some((destination, groups, exit)) = routing else {
        // Deleted, or left without groups or exits: its live rule goes.
        let (rule_id, rule) = (entry.rule_id.clone()?, live?);
        // UniFork never writes a rule type it does not manage, deletes included.
        let read_only = current(&entry.stored).is_some_and(|d| d.read_only.is_some());
        let blocked = if read_only {
            Reason::ReadOnly
        } else {
            Reason::NeedsConfirmation
        };
        return Some(PlanItem {
            id: destination_key(id),
            kind: PlanKind::DeleteRule(id, rule_id, rule.revision.clone()),
            title: format!("Delete rule \"{}\"", rule.name),
            affects: vec![id],
            blocked: vec![blocked],
            needs_confirmation: !read_only,
            rule_name: Some(rule.name.clone()),
            recreate: false,
        });
    };

    let mut reasons: Vec<Reason> = Vec::new();
    let resolved = match version {
        Version::Current => entry.resolved.as_ref(),
        // A version of another config than the destination's says nothing
        // about it: the rule was written for a config not applied (yet).
        Version::Synced | Version::SyncedOn(_) => {
            let hash = SourceConfig::of(destination).map(|c| c.hash());
            entry
                .synced
                .as_ref()
                .filter(|v| Some(&v.config_hash) == hash.as_ref())
        }
    };
    let target = target_of(destination, &entry.addresses, resolved);
    let comparable = target.is_ok() || destination.read_only.is_some();
    let target = target.unwrap_or_else(|reason| {
        let summary = reason.to_string();
        reasons.push(reason);
        RuleTarget::Unsupported { summary }
    });
    reasons.extend(over_limit(&target, caps));
    let mut desired = rule_with(destination, &groups, target, &exit);
    if let Members::Some { networks, .. } = &desired.sources {
        for network in networks {
            if !state.networks.iter().any(|n| n.id == *network) {
                reasons.push(Reason::NetworkMissing(network.0.clone()));
            }
        }
    }
    if !state.exits.iter().any(|e| e.id == exit) {
        reasons.push(Reason::ExitMissing);
    }

    if let Some(name) = names.get(&id) {
        desired.name = name.clone();
    }
    let name = desired.name.clone();
    // R18: a router rule no destination links to keeps its name. The
    // destination links to it when it is exactly the rule it would create.
    let unlinked = unlinked_rule(model, state, &name);
    // Linked to a rule the router no longer has (a live one is updated above).
    let recreate = entry.rule_id.is_some();
    let (kind, title) = match (&entry.rule_id, live) {
        (Some(rule_id), Some(live)) => {
            let with_target = destination.read_only.is_none();
            if comparable && same_rule(&desired, live, with_target) {
                return None;
            }
            if unlinked.is_some() && live.name != name {
                reasons.push(Reason::UnlinkedName);
            }
            // The router's hand-edited list stands until the user decides;
            // any update would write the tracked addresses over it.
            if hand_edit(entry, live).is_some() {
                reasons.push(Reason::HandEdit);
            }
            desired.id = Some(rule_id.clone());
            (
                PlanKind::UpdateRule(id, rule_id.clone(), desired, live.revision.clone()),
                format!("Update rule \"{name}\""),
            )
        }
        _ => match unlinked {
            Some(
                rule @ RouterRule {
                    id: Some(rule_id), ..
                },
            ) if reasons.is_empty() && same_rule(&desired, rule, true) => (
                PlanKind::LinkRule(id, rule_id.clone()),
                format!("Link the destination to rule \"{name}\" on the router"),
            ),
            _ => {
                if unlinked.is_some() {
                    reasons.push(Reason::UnlinkedName);
                }
                let title = if recreate {
                    format!("Create rule \"{name}\" again: the router no longer has it")
                } else {
                    format!("Create rule \"{name}\"")
                };
                (PlanKind::CreateRule(id, desired), title)
            }
        },
    };
    let recreate = recreate && matches!(kind, PlanKind::CreateRule(..));
    Some(PlanItem {
        id: destination_key(id),
        kind,
        title,
        affects: vec![id],
        blocked: reasons,
        needs_confirmation: false,
        rule_name: Some(name),
        recreate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        driver::{ExitKind, ExitStatus, RouterExit, RouterNetwork, RuleOrder, RuleTarget},
        model::{AddressValue, DestinationKind, ExitId, Members, NetworkId, Origin, Ports},
        store::Store,
    };

    const EXIT: &str = "wg1";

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

    fn destination(name: &str, kind: DestinationKind) -> Destination {
        Destination {
            id: DestinationId(0),
            name: name.into(),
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

    /// `d` routed from `group` through `EXIT`.
    fn routed_to(mut d: Destination, group: GroupId) -> Destination {
        d.groups = BTreeSet::from([group]);
        d.exits = vec![ExitId(EXIT.into())];
        d
    }

    fn group(id: i64, members: Members) -> Group {
        Group {
            id: GroupId(id),
            name: format!("Группа {id}"),
            members,
        }
    }

    fn caps(max_addresses: usize) -> Capabilities {
        Capabilities {
            kill_switch: true,
            router_domains: true,
            rule_order: RuleOrder::Undocumented,
            max_addresses,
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

    fn exit(id: &str, status: ExitStatus) -> RouterExit {
        RouterExit {
            id: ExitId(id.into()),
            name: id.into(),
            kind: ExitKind::WireGuard,
            enabled: true,
            status,
            addresses: Vec::new(),
            peer: None,
            server: None,
        }
    }

    fn state(rules: Vec<RouterRule>) -> RouterState {
        RouterState {
            networks: vec![network("lan"), network("guest")],
            clients: Vec::new(),
            exits: vec![exit(EXIT, ExitStatus::Connected)],
            rules,
        }
    }

    fn router_rule(id: &str, name: &str, sources: Members, addresses: &[&str]) -> RouterRule {
        RouterRule {
            id: Some(RuleId(id.into())),
            name: name.into(),
            enabled: true,
            kill_switch: false,
            sources,
            target: RuleTarget::Addresses {
                values: values(addresses),
                ports: Ports::default(),
            },
            exit: ExitId(EXIT.into()),
            revision: format!("rev-{id}"),
        }
    }

    fn applied_group(repo: &Repo, name: &str, m: Members) -> Result<GroupId, StoreError> {
        let id = repo.save_group_draft(None, name.into(), m)?;
        repo.promote(Entity::Group(id))?;
        Ok(id)
    }

    /// An applied destination without routing.
    fn applied_destination(
        repo: &Repo,
        name: &str,
        addresses: &[&str],
    ) -> Result<DestinationId, StoreError> {
        let id = repo.save_destination_draft(
            None,
            destination(name, DestinationKind::Addresses),
            entries(addresses),
        )?;
        repo.promote(Entity::Destination(id))?;
        Ok(id)
    }

    /// Draft routing of `d` from `group` through `EXIT`.
    fn draft_routing(repo: &Repo, d: DestinationId, group: GroupId) -> Result<(), StoreError> {
        let exits = vec![ExitId(EXIT.into())];
        repo.save_routing(d, BTreeSet::from([group]), exits, true, false)
    }

    /// Applied routing of `d` from `group` through `EXIT`, linked to `rule`.
    fn applied_routing(
        repo: &Repo,
        d: DestinationId,
        group: GroupId,
        rule: Option<&str>,
    ) -> Result<(), StoreError> {
        draft_routing(repo, d, group)?;
        repo.promote(Entity::Destination(d))?;
        if let Some(rule) = rule {
            repo.set_destination_rule(d, Some(&RuleId(rule.into())))?;
        }
        Ok(())
    }

    async fn plan_with(store: &Store, state: &RouterState, caps: &Capabilities) -> Vec<PlanItem> {
        let model = store.read(EffectiveModel::load).await.unwrap();
        build_plan(&model, state, caps)
    }

    async fn plan(store: &Store, state: &RouterState) -> Vec<PlanItem> {
        plan_with(store, state, &caps(100)).await
    }

    fn rule_of(item: &PlanItem) -> &RouterRule {
        match &item.kind {
            PlanKind::CreateRule(_, rule) | PlanKind::UpdateRule(_, _, rule, _) => rule,
            other => panic!("expected a rule write, got {other:?}"),
        }
    }

    /// One applied destination "site.example.com" (lan → 192.0.2.1) linked to router rule r1.
    async fn live_destination(store: &Store) -> (GroupId, DestinationId, RouterState) {
        let (g, d) = store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let d = applied_destination(repo, "site.example.com", &["192.0.2.1"])?;
                applied_routing(repo, d, g, Some("r1"))?;
                Ok((g, d))
            })
            .await
            .unwrap();
        let state = state(vec![router_rule(
            "r1",
            "site.example.com",
            members(&["lan"]),
            &["192.0.2.1"],
        )]);
        (g, d, state)
    }

    fn set_kill_switch(repo: &Repo, d: DestinationId, g: GroupId) -> Result<(), StoreError> {
        let exits = vec![ExitId(EXIT.into())];
        repo.save_routing(d, BTreeSet::from([g]), exits, true, true)
    }

    #[tokio::test]
    async fn rule_items_carry_the_rule_name_and_whether_it_is_recreated() {
        let store = Store::open_memory();
        let (g, d, live) = live_destination(&store).await;
        store
            .write(move |repo| set_kill_switch(repo, d, g))
            .await
            .unwrap();

        let items = plan(&store, &live).await;
        assert!(matches!(items[0].kind, PlanKind::UpdateRule(..)));
        assert_eq!(items[0].id, format!("destination:{}", d.0));
        assert_eq!(items[0].rule_name.as_deref(), Some("site.example.com"));
        assert!(!items[0].recreate);

        // The linked rule is gone from the router: it is created again.
        let items = plan(&store, &state(Vec::new())).await;
        assert!(matches!(items[0].kind, PlanKind::CreateRule(..)));
        assert_eq!(items[0].rule_name.as_deref(), Some("site.example.com"));
        assert!(items[0].recreate);

        // A delete names the rule as the router has it.
        let mut renamed = live.clone();
        renamed.rules[0].name = "старое имя".into();
        store
            .write(move |repo| repo.mark_deleted(Entity::Destination(d)))
            .await
            .unwrap();
        let items = plan(&store, &renamed).await;
        assert!(matches!(items[0].kind, PlanKind::DeleteRule(..)));
        assert_eq!(items[0].rule_name.as_deref(), Some("старое имя"));
        assert!(!items[0].recreate);
    }

    #[tokio::test]
    async fn group_edit_yields_update_per_destination() {
        let store = Store::open_memory();
        let (group, destinations) = store
            .write(|repo| {
                let group = applied_group(repo, "Дом", members(&["lan", "guest"]))?;
                let mut destinations = Vec::new();
                for n in 1..=4 {
                    let d = applied_destination(
                        repo,
                        &format!("site{n}.example.com"),
                        &[&format!("192.0.2.{n}")],
                    )?;
                    applied_routing(repo, d, group, Some(&format!("r{n}")))?;
                    destinations.push(d);
                }
                Ok((group, destinations))
            })
            .await
            .unwrap();
        let rules = (1..=4)
            .map(|n| {
                router_rule(
                    &format!("r{n}"),
                    &format!("site{n}.example.com"),
                    members(&["lan", "guest"]),
                    &[&format!("192.0.2.{n}")],
                )
            })
            .collect();
        let state = state(rules);
        assert!(
            plan(&store, &state).await.is_empty(),
            "nothing to do without drafts"
        );

        store
            .write(move |repo| repo.save_group_draft(Some(group), "Дом".into(), members(&["lan"])))
            .await
            .unwrap();
        let items = plan(&store, &state).await;

        assert_eq!(items.len(), 4);
        for (n, (item, destination)) in (1..=4).zip(items.iter().zip(&destinations)) {
            assert_eq!(item.id, format!("destination:{}", destination.0));
            assert_eq!(item.affects, vec![*destination]);
            assert_eq!(item.blocked, []);
            let PlanKind::UpdateRule(d, rule_id, rule, revision) = &item.kind else {
                panic!("expected an update, got {:?}", item.kind);
            };
            assert_eq!(d, destination);
            assert_eq!(*rule_id, RuleId(format!("r{n}")));
            assert_eq!(*revision, format!("rev-r{n}"));
            assert_eq!(rule.id, Some(rule_id.clone()));
            assert_eq!(rule.name, format!("site{n}.example.com"));
            assert_eq!(rule.sources, members(&["lan"]));
        }
    }

    #[tokio::test]
    async fn new_group_without_destination_is_local_only() {
        let store = Store::open_memory();
        let group = store
            .write(|repo| repo.save_group_draft(None, "Дом".into(), members(&["lan"])))
            .await
            .unwrap();

        let items = plan(&store, &state(Vec::new())).await;

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, format!("group:{}", group.0));
        assert_eq!(items[0].kind, PlanKind::LocalOnly(Entity::Group(group)));
        assert_eq!(items[0].blocked, []);
        assert!(items[0].affects.is_empty());
        assert!(items[0].title.contains("Дом"), "{}", items[0].title);
    }

    #[tokio::test]
    async fn group_rename_only_is_local_only() {
        let store = Store::open_memory();
        let (group, destination, state) = live_destination(&store).await;
        store
            .write(move |repo| repo.save_group_draft(Some(group), "Офис".into(), members(&["lan"])))
            .await
            .unwrap();

        let items = plan(&store, &state).await;

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, PlanKind::LocalOnly(Entity::Group(group)));
        assert_eq!(items[0].affects, vec![destination]);
    }

    #[tokio::test]
    async fn read_only_destination_does_not_block_group_rename() {
        let store = Store::open_memory();
        let group = store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let mut d = routed_to(destination("legacy", DestinationKind::Addresses), g);
                d.read_only = Some("неизвестный тип".into());
                let d = repo.save_destination_draft(None, d, Vec::new())?;
                repo.promote(Entity::Destination(d))?;
                repo.set_destination_rule(d, Some(&RuleId("r1".into())))?;
                repo.save_group_draft(Some(g), "Офис".into(), members(&["lan"]))
            })
            .await
            .unwrap();
        let mut live = router_rule("r1", "legacy", members(&["lan"]), &[]);
        live.target = RuleTarget::Unsupported {
            summary: "неизвестный тип".into(),
        };

        let items = plan(&store, &state(vec![live])).await;

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, PlanKind::LocalOnly(Entity::Group(group)));
    }

    #[tokio::test]
    async fn destination_draft_without_rule_change_is_local_only() {
        let store = Store::open_memory();
        let (group, d, state) = live_destination(&store).await;
        store
            .write(move |repo| {
                let mut draft = routed_to(
                    destination("site.example.com", DestinationKind::Addresses),
                    group,
                );
                draft.internal = true;
                repo.save_destination_draft(Some(d), draft, entries(&["192.0.2.1"]))
            })
            .await
            .unwrap();

        let items = plan(&store, &state).await;

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, PlanKind::LocalOnly(Entity::Destination(d)));
        assert_eq!(items[0].id, format!("destination:{}", d.0));
        assert_eq!(items[0].affects, vec![d]);
    }

    #[tokio::test]
    async fn deleted_live_destination_needs_confirmation() {
        let store = Store::open_memory();
        let (_, d, state) = live_destination(&store).await;
        store
            .write(move |repo| repo.mark_deleted(Entity::Destination(d)))
            .await
            .unwrap();

        let items = plan(&store, &state).await;

        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].kind,
            PlanKind::DeleteRule(d, RuleId("r1".into()), "rev-r1".into())
        );
        assert_eq!(items[0].blocked, [Reason::NeedsConfirmation]);
        assert!(items[0].needs_confirmation);
        assert_eq!(items[0].affects, vec![d]);
    }

    /// Review Focus 2: no groups or no exits left on an applied destination.
    #[tokio::test]
    async fn empty_routing_deletes_the_rule_with_confirmation() {
        for (groups, exits) in [(false, true), (true, false)] {
            let store = Store::open_memory();
            let (g, d, state) = live_destination(&store).await;
            store
                .write(move |repo| {
                    let groups = if groups {
                        BTreeSet::from([g])
                    } else {
                        BTreeSet::new()
                    };
                    let exits = if exits {
                        vec![ExitId(EXIT.into())]
                    } else {
                        Vec::new()
                    };
                    repo.save_routing(d, groups, exits, true, false)
                })
                .await
                .unwrap();

            let items = plan(&store, &state).await;

            assert_eq!(items.len(), 1, "{items:?}");
            assert_eq!(
                items[0].kind,
                PlanKind::DeleteRule(d, RuleId("r1".into()), "rev-r1".into())
            );
            assert_eq!(items[0].blocked, [Reason::NeedsConfirmation]);
            assert!(items[0].needs_confirmation);
        }
    }

    #[tokio::test]
    async fn read_only_destination_delete_is_blocked_without_confirmation() {
        let store = Store::open_memory();
        let destination_id = store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let mut d = routed_to(destination("legacy", DestinationKind::Addresses), g);
                d.read_only = Some("неизвестный тип".into());
                let d = repo.save_destination_draft(None, d, Vec::new())?;
                repo.promote(Entity::Destination(d))?;
                repo.set_destination_rule(d, Some(&RuleId("r1".into())))?;
                repo.mark_deleted(Entity::Destination(d))?;
                Ok(d)
            })
            .await
            .unwrap();
        let state = state(vec![router_rule("r1", "legacy", members(&["lan"]), &[])]);

        let items = plan(&store, &state).await;

        assert_eq!(items.len(), 1);
        assert!(matches!(items[0].kind, PlanKind::DeleteRule(d, ..) if d == destination_id));
        assert_eq!(items[0].blocked, [Reason::ReadOnly]);
        assert!(!items[0].needs_confirmation);
    }

    #[tokio::test]
    async fn group_deleted_with_its_live_destination_waits_for_it() {
        let store = Store::open_memory();
        let (group, d, state) = live_destination(&store).await;
        store
            .write(move |repo| {
                repo.mark_deleted(Entity::Destination(d))?;
                repo.mark_deleted(Entity::Group(group))
            })
            .await
            .unwrap();

        let items = plan(&store, &state).await;

        let kinds: Vec<_> = items.iter().map(|i| i.kind.clone()).collect();
        assert_eq!(
            kinds,
            [
                PlanKind::DeleteRule(d, RuleId("r1".into()), "rev-r1".into()),
                PlanKind::LocalOnly(Entity::Group(group)),
            ]
        );
        assert_eq!(
            items[1].affects,
            vec![d],
            "group delete waits for its destination"
        );
        assert!(!items[1].needs_confirmation);
    }

    #[tokio::test]
    async fn destination_delete_without_rule_is_local_only() {
        let store = Store::open_memory();
        let d = store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let d = applied_destination(repo, "site.example.com", &["192.0.2.1"])?;
                applied_routing(repo, d, g, None)?;
                repo.mark_deleted(Entity::Destination(d))?;
                Ok(d)
            })
            .await
            .unwrap();

        let items = plan(&store, &state(Vec::new())).await;

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, PlanKind::LocalOnly(Entity::Destination(d)));
        assert_eq!(items[0].blocked, []);
    }

    #[tokio::test]
    async fn missing_router_rule_is_created_again() {
        let store = Store::open_memory();
        let (group, d, _) = live_destination(&store).await;
        store
            .write(move |repo| set_kill_switch(repo, d, group))
            .await
            .unwrap();

        let items = plan(&store, &state(Vec::new())).await;

        assert_eq!(items.len(), 1);
        let PlanKind::CreateRule(id, rule) = &items[0].kind else {
            panic!("expected a create, got {:?}", items[0].kind);
        };
        assert_eq!(*id, d);
        assert_eq!(rule.id, None);
        assert!(rule.kill_switch);
        assert!(items[0].title.contains("again"), "{}", items[0].title);
        assert_eq!(items[0].blocked, []);
    }

    #[tokio::test]
    async fn missing_network_blocks_destination() {
        let store = Store::open_memory();
        let d = store
            .write(|repo| {
                let g = applied_group(repo, "Лаборатория", members(&["lab"]))?;
                let d = applied_destination(repo, "site.example.com", &["192.0.2.1"])?;
                draft_routing(repo, d, g)?;
                Ok(d)
            })
            .await
            .unwrap();

        let items = plan(&store, &state(Vec::new())).await;

        assert_eq!(items.len(), 1);
        assert!(matches!(items[0].kind, PlanKind::CreateRule(id, _) if id == d));
        assert_eq!(items[0].blocked, [Reason::NetworkMissing("lab".into())]);
    }

    /// Review Focus 5: all devices in one group make the rule's source all.
    #[tokio::test]
    async fn all_devices_group_wins_sources() {
        let (lan, all) = (group(1, members(&["lan"])), group(2, Members::All));
        assert_eq!(sources_of(&[&lan, &all]), Members::All);
        let guest = group(3, members(&["guest"]));
        assert_eq!(sources_of(&[&lan, &guest]), members(&["lan", "guest"]));

        let store = Store::open_memory();
        store
            .write(|repo| {
                let lan = applied_group(repo, "Дом", members(&["lan"]))?;
                let all = applied_group(repo, "Все устройства", Members::All)?;
                let d = applied_destination(repo, "site.example.com", &["192.0.2.1"])?;
                let exits = vec![ExitId(EXIT.into())];
                repo.save_routing(d, BTreeSet::from([lan, all]), exits, true, false)
            })
            .await
            .unwrap();

        let items = plan(&store, &state(Vec::new())).await;

        assert_eq!(items.len(), 1);
        assert_eq!(rule_of(&items[0]).sources, Members::All);
    }

    #[test]
    fn desired_exit_keeps_a_connected_live_exit() {
        let (a, b) = (ExitId("a".into()), ExitId("b".into()));
        let mut d = destination("site.example.com", DestinationKind::Everything);
        d.exits = vec![a.clone(), b.clone()];
        let mut live = router_rule("r1", "site.example.com", members(&["lan"]), &[]);
        live.exit = b.clone();
        let with = |a_status, b_status| RouterState {
            exits: vec![exit("a", a_status), exit("b", b_status)],
            ..state(Vec::new())
        };
        use ExitStatus::{Connected, Connecting, Disconnected};

        let both = with(Connected, Connected);
        assert_eq!(desired_exit(&d, Some(&live), &both), Some(b.clone()));
        let b_down = with(Connected, Disconnected);
        assert_eq!(desired_exit(&d, Some(&live), &b_down), Some(a.clone()));
        let none = with(Connecting, Disconnected);
        assert_eq!(desired_exit(&d, Some(&live), &none), Some(a.clone()));
        // Without a live rule the first connected one wins.
        let a_down = with(Disconnected, Connected);
        assert_eq!(desired_exit(&d, None, &a_down), Some(b.clone()));
        // A single exit is used whatever its state; none gives none.
        d.exits = vec![a.clone()];
        assert_eq!(desired_exit(&d, Some(&live), &none), Some(a));
        d.exits.clear();
        assert_eq!(desired_exit(&d, Some(&live), &both), None);
    }

    /// M3: a VPN going down on its own never puts anything into the queue.
    #[tokio::test]
    async fn a_down_exit_of_a_clean_destination_plans_nothing() {
        let store = Store::open_memory();
        store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let d = applied_destination(repo, "site.example.com", &["192.0.2.1"])?;
                let exits = vec![ExitId("a".into()), ExitId("b".into())];
                repo.save_routing(d, BTreeSet::from([g]), exits, true, false)?;
                repo.promote(Entity::Destination(d))?;
                repo.set_destination_rule(d, Some(&RuleId("r1".into())))?;
                Ok(())
            })
            .await
            .unwrap();
        let mut live = router_rule("r1", "site.example.com", members(&["lan"]), &["192.0.2.1"]);
        live.exit = ExitId("b".into());
        let down = RouterState {
            exits: vec![
                exit("a", ExitStatus::Connected),
                exit("b", ExitStatus::Disconnected),
            ],
            ..state(vec![live])
        };

        assert_eq!(plan(&store, &down).await, []);
    }

    /// M3: the plan does not switch a live rule off a down exit; failover does.
    #[tokio::test]
    async fn clean_multi_exit_with_live_disconnected_plans_nothing() {
        let store = Store::open_memory();
        store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let d = applied_destination(repo, "site.example.com", &["192.0.2.1"])?;
                let exits = vec![ExitId("a".into()), ExitId("b".into())];
                repo.save_routing(d, BTreeSet::from([g]), exits, true, false)?;
                repo.promote(Entity::Destination(d))?;
                repo.set_destination_rule(d, Some(&RuleId("r1".into())))?;
                Ok(())
            })
            .await
            .unwrap();
        let mut live = router_rule("r1", "site.example.com", members(&["lan"]), &["192.0.2.1"]);
        live.exit = ExitId("a".into());
        let down = RouterState {
            exits: vec![
                exit("a", ExitStatus::Disconnected),
                exit("b", ExitStatus::Connected),
            ],
            ..state(vec![live])
        };

        assert_eq!(plan(&store, &down).await, []);
    }

    #[tokio::test]
    async fn duplicate_rule_name_gets_suffix() {
        let store = Store::open_memory();
        store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                for n in 1..=2 {
                    let d = applied_destination(repo, "example.com", &[&format!("192.0.2.{n}")])?;
                    draft_routing(repo, d, g)?;
                }
                Ok(())
            })
            .await
            .unwrap();
        // A router rule UniFork does not manage already holds "example.com (2)".
        let state = state(vec![router_rule(
            "foreign",
            "example.com (2)",
            members(&["lan"]),
            &["198.51.100.1"],
        )]);

        let items = plan(&store, &state).await;

        // R18: suffixes settle clashes between destinations only.
        let names: Vec<_> = items.iter().map(|i| rule_of(i).name.as_str()).collect();
        assert_eq!(names, ["example.com", "example.com (2)"]);
        assert_eq!(items[0].blocked, []);
        assert_eq!(items[1].blocked, [Reason::UnlinkedName]);
    }

    /// R18: a destination never takes the name of a router rule UniFork does
    /// not link, nor a suffix around it.
    #[tokio::test]
    async fn name_of_an_unlinked_router_rule_blocks_the_destination() {
        let store = Store::open_memory();
        let d = store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let d = applied_destination(repo, "example.com", &["192.0.2.1"])?;
                draft_routing(repo, d, g)?;
                Ok(d)
            })
            .await
            .unwrap();
        let state = state(vec![router_rule(
            "foreign",
            "example.com",
            members(&["lan"]),
            &["198.51.100.1"],
        )]);

        let items = plan(&store, &state).await;

        assert_eq!(items.len(), 1);
        assert!(matches!(items[0].kind, PlanKind::CreateRule(id, _) if id == d));
        assert_eq!(rule_of(&items[0]).name, "example.com");
        assert_eq!(items[0].blocked, [Reason::UnlinkedName]);
        assert!(!items[0].needs_confirmation);
    }

    #[tokio::test]
    async fn empty_addresses_never_become_everything() {
        let home = group(1, members(&["lan"]));
        let exit = ExitId(EXIT.into());
        for (kind, reason) in [
            (DestinationKind::Addresses, Reason::NoAddresses),
            (DestinationKind::Domains, Reason::NotResolved),
            (DestinationKind::List, Reason::NotResolved),
        ] {
            let d = destination("example.com", kind);
            assert_eq!(desired_rule(&d, &[&home], &[], None, &exit), Err(reason));
        }
        // Own addresses alone do not make up for a version not yet obtained.
        let d = destination("example.com", DestinationKind::Domains);
        assert_eq!(
            desired_rule(&d, &[&home], &entries(&["192.0.2.1"]), None, &exit),
            Err(Reason::NotResolved)
        );
        let everything = desired_rule(
            &destination("Всё", DestinationKind::Everything),
            &[&home],
            &[],
            None,
            &exit,
        )
        .unwrap();
        assert_eq!(everything.target, RuleTarget::Everything);

        let store = Store::open_memory();
        store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let d = applied_destination(repo, "example.com", &[])?;
                draft_routing(repo, d, g)
            })
            .await
            .unwrap();

        let items = plan(&store, &state(Vec::new())).await;

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].blocked, [Reason::NoAddresses]);
        assert_ne!(rule_of(&items[0]).target, RuleTarget::Everything);
    }

    #[test]
    fn desired_rule_maps_destination_kinds() {
        let home = group(1, members(&["lan"]));
        let exit = ExitId(EXIT.into());
        let mut d = destination("example.com", DestinationKind::Addresses);
        d.ports = Ports::parse("443").unwrap();
        d.enabled = false;
        d.kill_switch = true;
        let rule = desired_rule(&d, &[&home], &entries(&["192.0.2.1"]), None, &exit).unwrap();
        assert_eq!(
            rule.target,
            RuleTarget::Addresses {
                values: values(&["192.0.2.1"]),
                ports: Ports::parse("443").unwrap(),
            }
        );
        assert_eq!(rule.name, "example.com");
        assert_eq!(rule.sources, members(&["lan"]));
        assert_eq!(rule.exit, exit);
        assert!(!rule.enabled && rule.kill_switch);
        assert_eq!((rule.id, rule.revision.as_str()), (None, ""));

        d.kind = DestinationKind::RouterDomains;
        d.domains = vec!["example.net".into()];
        let rule = desired_rule(&d, &[&home], &[], None, &exit).unwrap();
        assert_eq!(
            rule.target,
            RuleTarget::RouterDomains {
                domains: vec!["example.net".into()],
                ports: Ports::parse("443").unwrap(),
            }
        );
    }

    #[tokio::test]
    async fn blocked_reasons_for_exit_read_only_and_size() {
        let store = Store::open_memory();
        store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let d = applied_destination(repo, "big.example.com", &["192.0.2.1", "192.0.2.2"])?;
                let exits = vec![ExitId("gone".into())];
                repo.save_routing(d, BTreeSet::from([g]), exits, true, false)?;
                let mut ro =
                    routed_to(destination("ro.example.com", DestinationKind::Addresses), g);
                ro.read_only = Some("неизвестный тип".into());
                repo.save_destination_draft(None, ro, entries(&["192.0.2.3"]))
            })
            .await
            .unwrap();

        let items = plan_with(&store, &state(Vec::new()), &caps(1)).await;

        let blocked: Vec<_> = items.iter().map(|i| i.blocked.clone()).collect();
        assert_eq!(
            blocked,
            [
                vec![
                    Reason::TooManyAddresses { count: 2, max: 1 },
                    Reason::ExitMissing
                ],
                vec![Reason::ReadOnly],
            ]
        );
    }

    #[tokio::test]
    async fn items_are_ordered_deletes_updates_creates_local() {
        let store = Store::open_memory();
        let (created, updated, deleted, group) = store
            .write(|repo| {
                let g = applied_group(repo, "Дом", members(&["lan"]))?;
                let created = applied_destination(repo, "a.example.com", &["192.0.2.1"])?;
                draft_routing(repo, created, g)?;
                let updated = applied_destination(repo, "b.example.com", &["192.0.2.2"])?;
                applied_routing(repo, updated, g, Some("r2"))?;
                let exits = vec![ExitId(EXIT.into())];
                repo.save_routing(updated, BTreeSet::from([g]), exits, false, false)?;
                let deleted = applied_destination(repo, "c.example.com", &["192.0.2.3"])?;
                applied_routing(repo, deleted, g, Some("r3"))?;
                repo.mark_deleted(Entity::Destination(deleted))?;
                let group = repo.save_group_draft(None, "Пустая".into(), members(&["guest"]))?;
                Ok((created, updated, deleted, group))
            })
            .await
            .unwrap();
        let state = state(vec![
            router_rule("r2", "b.example.com", members(&["lan"]), &["192.0.2.2"]),
            router_rule("r3", "c.example.com", members(&["lan"]), &["192.0.2.3"]),
        ]);

        let items = plan(&store, &state).await;

        let ids: Vec<_> = items.iter().map(|i| i.id.clone()).collect();
        assert_eq!(
            ids,
            [
                format!("destination:{}", deleted.0),
                format!("destination:{}", updated.0),
                format!("destination:{}", created.0),
                format!("group:{}", group.0),
            ]
        );
    }
}
