use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use serde::{Deserialize, Serialize};

use super::{MAX_BYTES, invalid};
use crate::{
    core::{
        settings::{draft::LocalSettings, refresh},
        source::normalize_domain,
    },
    driver::{ExitKind, RouterState},
    fetch::check_list_url,
    model::{
        AddressEntry, Destination, DestinationId, DestinationKind, ExitId, Group, GroupId, Mac,
        Members, NetworkId, Ports, RefreshSettings, Timestamp, validate_name,
    },
    store::{Repo, StoreError},
};

const FORMAT: &str = "unifork-settings";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SettingsFile {
    format: String,
    version: u32,
    app_version: String,
    exported_at: Timestamp,
    pub groups: Vec<Group>,
    pub destinations: Vec<DestinationFile>,
    pub networks: BTreeMap<NetworkId, String>,
    pub exits: BTreeMap<ExitId, ExitFile>,
    #[serde(with = "RefreshData")]
    pub refresh: RefreshSettings,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DestinationFile {
    #[serde(with = "DestinationData")]
    pub destination: Destination,
    pub addresses: Vec<AddressEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExitFile {
    pub name: Option<String>,
    pub kind: Option<ExitKind>,
    pub label: Option<String>,
}

// The v1 schema lists the fields explicitly. Changes to persisted model
// defaults and router-only fields must not change the portable file format.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Destination", deny_unknown_fields)]
struct DestinationData {
    id: DestinationId,
    name: String,
    kind: DestinationKind,
    domains: Vec<String>,
    list_url: Option<String>,
    ports: Ports,
    resolvers: Vec<IpAddr>,
    internal: bool,
    #[serde(skip)]
    read_only: Option<String>,
    groups: BTreeSet<GroupId>,
    exits: Vec<ExitId>,
    enabled: bool,
    kill_switch: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "RefreshSettings", deny_unknown_fields)]
struct RefreshData {
    resolvers: Vec<IpAddr>,
    ttl_min: u32,
    ttl_max: u32,
    list_minutes: u32,
    stale_after: u32,
    shrink: f64,
    grow: f64,
    widest_v4: u8,
    widest_v6: u8,
    keep_days: u32,
    keep_count: usize,
}

impl SettingsFile {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, StoreError> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("Settings file exceeds 8 MiB"));
        }
        #[derive(Deserialize)]
        struct Header {
            format: String,
            version: u32,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(invalid)?;
        if header.format != FORMAT {
            return Err(invalid("Unknown settings file format"));
        }
        if header.version != VERSION {
            return Err(invalid(format!(
                "Unsupported settings file version {} (supported: {VERSION})",
                header.version
            )));
        }
        let mut file: Self = serde_json::from_slice(bytes).map_err(invalid)?;
        file.validate()?;
        Ok(file)
    }

    fn validate(&mut self) -> Result<(), StoreError> {
        refresh::validate(&self.refresh).map_err(invalid)?;
        let mut groups = BTreeSet::new();
        for group in &mut self.groups {
            group.name = validate_name(&group.name).map_err(invalid)?;
            if group.id.0 <= 0 || !groups.insert(group.id) {
                return Err(invalid("Group IDs must be positive and unique"));
            }
            if let Members::Some { networks, devices } = &mut group.members {
                *devices = devices
                    .iter()
                    .map(|mac| Mac::parse(mac.as_str()))
                    .collect::<Result<_, _>>()
                    .map_err(invalid)?;
                Members::some(networks.clone(), devices.clone()).map_err(invalid)?;
            }
        }
        let mut destinations = BTreeSet::new();
        for entry in &mut self.destinations {
            let d = &mut entry.destination;
            d.name = validate_name(&d.name).map_err(invalid)?;
            if d.id.0 <= 0 || !destinations.insert(d.id) {
                return Err(invalid("Destination IDs must be positive and unique"));
            }
            if !d.groups.is_subset(&groups) {
                return Err(invalid(format!(
                    "{} references a group missing from the file",
                    d.name
                )));
            }
            if d.resolvers.len() > 5 {
                return Err(invalid(format!("{} has more than 5 DNS resolvers", d.name)));
            }
            if d.exits.iter().collect::<BTreeSet<_>>().len() != d.exits.len() {
                return Err(invalid(format!("{} has duplicate exits", d.name)));
            }
            if matches!(d.kind, DestinationKind::Domains | DestinationKind::List) {
                if d.domains.len() > 100 {
                    return Err(invalid(format!("{} has more than 100 domains", d.name)));
                }
                for domain in &mut d.domains {
                    *domain = normalize_domain(domain).map_err(invalid)?;
                }
            }
            if let Some(url) = &mut d.list_url {
                *url = check_list_url(url).map_err(invalid)?.to_string();
            }
            let mut addresses = BTreeSet::new();
            for entry in &mut entry.addresses {
                if !addresses.insert(entry.value.to_string()) {
                    return Err(invalid(format!("{} has duplicate addresses", d.name)));
                }
                if entry.comment.chars().count() > 200
                    || entry.comment.chars().any(char::is_control)
                {
                    return Err(invalid(format!(
                        "{} has an invalid address comment",
                        d.name
                    )));
                }
                if let Some(domain) = &mut entry.watch_domain {
                    if d.kind != DestinationKind::Addresses {
                        return Err(invalid("Only manual address lists can watch domains"));
                    }
                    *domain = normalize_domain(domain).map_err(invalid)?;
                }
            }
        }
        for exit in self.exits.values_mut() {
            if let Some(label) = &mut exit.label {
                *label = validate_name(label).map_err(invalid)?;
            }
        }
        Ok(())
    }
}

pub(super) fn export(
    repo: &Repo,
    state: &RouterState,
    now: Timestamp,
) -> Result<Vec<u8>, StoreError> {
    let groups: Vec<_> = repo
        .groups()?
        .into_iter()
        .filter_map(|row| row.applied)
        .collect();
    let mut destinations = Vec::new();
    for row in repo.destinations()? {
        if let Some(mut destination) = row.applied.filter(|d| d.read_only.is_none()) {
            // Old or manually modified databases might bypass the editor's URL validation.
            destination.list_url = destination
                .list_url
                .as_deref()
                .and_then(|url| check_list_url(url).ok())
                .map(|url| url.to_string());
            let addresses = repo.applied_addresses(destination.id)?;
            destinations.push(DestinationFile {
                destination,
                addresses,
            });
        }
    }

    let LocalSettings {
        refresh,
        exit_labels,
    } = LocalSettings::applied(repo)?;
    let mut exits: BTreeMap<_, _> = state
        .exits
        .iter()
        .map(|exit| {
            (
                exit.id.clone(),
                ExitFile {
                    name: Some(exit.name.clone()),
                    kind: Some(exit.kind.clone()),
                    label: None,
                },
            )
        })
        .collect();
    for (id, label) in exit_labels {
        exits
            .entry(id)
            .or_insert(ExitFile {
                name: None,
                kind: None,
                label: None,
            })
            .label = Some(label);
    }
    let file = SettingsFile {
        format: FORMAT.into(),
        version: VERSION,
        app_version: env!("CARGO_PKG_VERSION").into(),
        exported_at: now,
        groups,
        destinations,
        networks: state
            .networks
            .iter()
            .map(|n| (n.id.clone(), n.name.clone()))
            .collect(),
        exits,
        refresh,
    };
    let bytes = encode(&file)?;
    if bytes.len() > MAX_BYTES {
        return Err(invalid(
            "Applied settings exceed the 8 MiB portable file limit",
        ));
    }
    Ok(bytes)
}

pub(super) fn encode(value: &impl Serialize) -> Result<Vec<u8>, StoreError> {
    serde_json::to_vec(value).map_err(|error| StoreError::Corrupt(error.to_string()))
}
