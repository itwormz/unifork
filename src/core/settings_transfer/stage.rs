use std::collections::{BTreeMap, BTreeSet};

use super::{Change, ImportPreview, Notice, file::SettingsFile, invalid};
use crate::{
    core::{
        plan::EffectiveModel,
        settings::draft::{self, LocalSettings},
        validate_exit_order,
    },
    driver::RouterState,
    model::{ExitId, GroupId, Members, NetworkId},
    store::{Draft, Entity, Repo, StoreError, Stored},
};

pub(super) fn replace(
    repo: &Repo,
    model: &EffectiveModel,
    state: &RouterState,
    file: SettingsFile,
    preview: &mut ImportPreview,
) -> Result<(), StoreError> {
    repo.discard_all_drafts()?;
    draft::discard(repo)?;
    let exits = resolve_exits(&file, state);
    let groups = stage_groups(repo, model, state, &file, preview)?;
    let mut retained = BTreeSet::new();
    for entry in file.destinations {
        let mut d = entry.destination;
        let existing = model
            .destinations
            .get(&d.id)
            .and_then(|entry| entry.stored.applied.as_ref());
        if existing.is_some_and(|d| d.read_only.is_some()) {
            preview.warn("occupied_id", &d.name);
        }
        let id = existing.filter(|d| d.read_only.is_none()).map(|d| d.id);
        retained.extend(id);
        let routed = !d.groups.is_empty() && !d.exits.is_empty();
        d.groups = d
            .groups
            .iter()
            .filter_map(|id| {
                groups.get(id).copied().or_else(|| {
                    preview.missing("group", &d.name, id.0.to_string());
                    None
                })
            })
            .collect();
        let mut mapped = BTreeSet::new();
        d.exits = d
            .exits
            .iter()
            .filter_map(|id| match exits.get(id) {
                Some(target) if mapped.insert(target.clone()) => Some(target.clone()),
                Some(_) => {
                    preview.warn("duplicate_exit", &d.name);
                    None
                }
                None => {
                    preview.missing("exit", &d.name, id.0.clone());
                    None
                }
            })
            .collect();
        validate_exit_order(&d.exits, &state.exits)
            .map_err(|error| invalid(format!("{}: {error}", d.name)))?;
        if routed && (d.groups.is_empty() || d.exits.is_empty()) {
            preview.warn("unrouted", &d.name);
        }
        repo.save_destination_draft(id, d, entry.addresses)?;
    }
    for applied in model
        .destinations
        .values()
        .filter_map(|entry| entry.stored.applied.as_ref())
    {
        if applied.read_only.is_none() && !retained.contains(&applied.id) {
            repo.mark_deleted(Entity::Destination(applied.id))?;
        }
    }

    let current = LocalSettings::applied(repo)?;
    let mut next = LocalSettings {
        refresh: file.refresh,
        exit_labels: BTreeMap::new(),
    };
    for (id, exit) in file.exits {
        if let Some(label) = exit.label {
            if let Some(target) = exits.get(&id) {
                if next.exit_labels.insert(target.clone(), label).is_some() {
                    return Err(invalid("Multiple exit labels match the same router exit"));
                }
            } else {
                preview.missing("exit_label", &label, id.0.clone());
                if let Some(old) = current.exit_labels.get(&id) {
                    next.exit_labels.insert(id, old.clone());
                }
            }
        }
    }
    if next != current {
        if next.refresh != current.refresh {
            preview.change("changed", "refresh", String::new());
        }
        for (id, label) in &next.exit_labels {
            match current.exit_labels.get(id) {
                None => preview.change("added", "exit_label", label.clone()),
                Some(old) if old != label => preview.change("changed", "exit_label", label.clone()),
                Some(_) => {}
            }
        }
        for (id, label) in &current.exit_labels {
            if !next.exit_labels.contains_key(id) {
                preview.change("removed", "exit_label", label.clone());
            }
        }
        next.stage(repo)?;
    }
    for row in repo.groups()? {
        preview.row("group", row, |g| g.name);
    }
    for row in repo.destinations()? {
        preview.row("destination", row, |d| d.name);
    }
    Ok(())
}

fn unique<T>(values: impl Iterator<Item = T>) -> Option<T> {
    let mut values = values.take(2);
    values.next().filter(|_| values.next().is_none())
}

fn resolve_exits(file: &SettingsFile, state: &RouterState) -> BTreeMap<ExitId, ExitId> {
    file.exits
        .iter()
        .filter_map(|(id, source)| {
            let target = state
                .exits
                .iter()
                .find(|exit| {
                    exit.id == *id && source.kind.as_ref().is_none_or(|kind| *kind == exit.kind)
                })
                .or_else(|| {
                    unique(state.exits.iter().filter(|exit| {
                        source.name.as_ref() == Some(&exit.name)
                            && source.kind.as_ref() == Some(&exit.kind)
                    }))
                })?;
            Some((id.clone(), target.id.clone()))
        })
        .collect()
}

fn resolve_network(id: &NetworkId, file: &SettingsFile, state: &RouterState) -> Option<NetworkId> {
    let name = file.networks.get(id)?;
    let target = state
        .networks
        .iter()
        .find(|n| n.local && n.id == *id && n.name == *name)
        .or_else(|| unique(state.networks.iter().filter(|n| n.local && n.name == *name)))?;
    Some(target.id.clone())
}

fn stage_groups(
    repo: &Repo,
    model: &EffectiveModel,
    state: &RouterState,
    file: &SettingsFile,
    preview: &mut ImportPreview,
) -> Result<BTreeMap<GroupId, GroupId>, StoreError> {
    let mut groups = BTreeMap::new();
    let mut retained: BTreeSet<_> = file.groups.iter().map(|g| g.id).collect();
    for group in &file.groups {
        let name = &group.name;
        let members = match &group.members {
            Members::All => Members::All,
            Members::Some { networks, devices } => {
                let networks: Vec<_> = networks
                    .iter()
                    .filter_map(|id| {
                        resolve_network(id, file, state).or_else(|| {
                            preview.missing("network", name, id.0.clone());
                            None
                        })
                    })
                    .collect();
                let devices: Vec<_> = devices
                    .iter()
                    .filter(|mac| {
                        if state.clients.iter().any(|client| client.mac == **mac) {
                            true
                        } else {
                            preview.missing("device", name, mac.to_string());
                            false
                        }
                    })
                    .cloned()
                    .collect();
                let Ok(members) = Members::some(networks, devices) else {
                    preview.warn("empty_group", name);
                    continue;
                };
                members
            }
        };
        let id = model
            .groups
            .get(&group.id)
            .and_then(|row| row.applied.as_ref())
            .map(|g| g.id);
        let target = repo.save_group_draft(id, name.clone(), members)?;
        groups.insert(group.id, target);
        retained.insert(target);
    }
    let protected: BTreeSet<_> = model
        .destinations
        .values()
        .filter_map(|entry| entry.stored.applied.as_ref())
        .filter(|d| d.read_only.is_some())
        .flat_map(|d| d.groups.iter().copied())
        .collect();
    for group in model.groups.values().filter_map(|row| row.applied.as_ref()) {
        if !retained.contains(&group.id) {
            if protected.contains(&group.id) {
                preview.warn("protected_group", &group.name);
            } else {
                repo.mark_deleted(Entity::Group(group.id))?;
            }
        }
    }
    Ok(groups)
}

impl ImportPreview {
    fn warn(&mut self, code: &'static str, name: &str) {
        self.warnings.push(Notice {
            code,
            name: name.into(),
            reference: None,
        });
    }

    fn missing(&mut self, code: &'static str, name: &str, reference: String) {
        self.unresolved.push(Notice {
            code,
            name: name.into(),
            reference: Some(reference),
        });
    }

    fn change(&mut self, action: &'static str, kind: &'static str, name: String) {
        self.changes.push(Change { action, kind, name });
    }

    fn row<T>(&mut self, kind: &'static str, row: Stored<T>, name: impl FnOnce(T) -> String) {
        match (row.applied, row.draft) {
            (applied, Some(Draft::Upsert(value))) => {
                self.change(
                    if applied.is_some() {
                        "changed"
                    } else {
                        "added"
                    },
                    kind,
                    name(value),
                );
            }
            (Some(value), Some(Draft::Delete)) => self.change("removed", kind, name(value)),
            _ => {}
        }
    }
}
