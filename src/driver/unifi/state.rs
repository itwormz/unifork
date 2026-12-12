use std::{collections::HashMap, net::IpAddr};

use serde_json::Value;

use crate::{driver as contract, model};

pub fn state_from_responses(
    networks: &[Value],
    clients: &[Value],
    routes: &[Value],
    connections: &[Value],
    devices: &[Value],
) -> contract::RouterState {
    let live_wan = live_wan_addresses(devices);
    let statuses: HashMap<&str, contract::ExitStatus> = connections
        .iter()
        .filter_map(|entry| {
            let status = match entry["status"].as_str()? {
                "CONNECTED" => contract::ExitStatus::Connected,
                "CONNECTING" => contract::ExitStatus::Connecting,
                "DISCONNECTED" => contract::ExitStatus::Disconnected,
                _ => contract::ExitStatus::Unknown,
            };
            Some((entry["network_id"].as_str()?, status))
        })
        .collect();
    let servers: HashMap<&str, IpAddr> = connections
        .iter()
        .filter_map(|entry| {
            let server = entry["remote_ip"].as_str()?.parse().ok()?;
            Some((entry["network_id"].as_str()?, server))
        })
        .collect();
    let mut local = Vec::new();
    let mut exits = Vec::new();
    for entry in networks {
        let (Some(id), Some(name)) = (entry["_id"].as_str(), entry["name"].as_str()) else {
            continue;
        };
        match entry["purpose"].as_str() {
            Some("corporate" | "guest" | "vlan-only") => local.push(contract::RouterNetwork {
                id: model::NetworkId(id.to_owned()),
                name: name.to_owned(),
                subnet: subnet(entry),
                vlan: vlan(entry),
                dhcp_dns: dhcp_dns(entry),
                local: true,
            }),
            Some(purpose @ ("wan" | "vpn-client")) => {
                let wan = purpose == "wan";
                exits.push(contract::RouterExit {
                    id: model::ExitId(id.to_owned()),
                    name: name.to_owned(),
                    kind: match entry["vpn_type"].as_str() {
                        _ if wan => contract::ExitKind::Wan,
                        Some("wireguard-client") => contract::ExitKind::WireGuard,
                        Some("openvpn-client") => contract::ExitKind::OpenVpn,
                        other => contract::ExitKind::Other(other.unwrap_or("vpn").to_owned()),
                    },
                    enabled: entry["enabled"].as_bool().unwrap_or(wan),
                    addresses: if wan {
                        wan_addresses(entry, &live_wan)
                    } else {
                        Vec::new()
                    },
                    peer: if wan { None } else { vpn_peer(entry) },
                    server: if wan { None } else { servers.get(id).copied() },
                    status: if wan {
                        contract::ExitStatus::Unknown
                    } else {
                        statuses
                            .get(id)
                            .copied()
                            .unwrap_or(contract::ExitStatus::Unknown)
                    },
                });
            }
            _ => {}
        }
    }
    contract::RouterState {
        networks: local,
        clients: clients.iter().filter_map(client).collect(),
        exits,
        rules: routes.iter().filter_map(rule).collect(),
    }
}

/// Live WAN addresses by network group (`WAN`, `WAN2`), from the gateway's interface report.
fn live_wan_addresses(devices: &[Value]) -> HashMap<&str, IpAddr> {
    devices
        .iter()
        .filter_map(|device| device["last_wan_interfaces"].as_object())
        .flatten()
        .filter_map(|(group, wan)| Some((group.as_str(), wan["ip"].as_str()?.parse().ok()?)))
        .collect()
}

fn wan_addresses(network: &Value, live: &HashMap<&str, IpAddr>) -> Vec<IpAddr> {
    let mut found: Vec<IpAddr> = network["wan_networkgroup"]
        .as_str()
        .and_then(|group| live.get(group).copied())
        .into_iter()
        .collect();
    let configured = network["wan_ip"].as_str().and_then(|ip| ip.parse().ok());
    found.extend(configured.filter(|ip| !found.contains(ip)));
    found
}

/// Server of a VPN client: the first `remote` of an OpenVPN profile or the
/// first `Endpoint` of a WireGuard one, without the port.
fn vpn_peer(network: &Value) -> Option<String> {
    let host = match network["vpn_type"].as_str()? {
        "openvpn-client" => network["openvpn_configuration"]
            .as_str()?
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("remote ")?
                    .split_whitespace()
                    .next()
            }),
        "wireguard-client" => network["wireguard_client_configuration_file"]
            .as_str()?
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                key.trim()
                    .eq_ignore_ascii_case("endpoint")
                    .then(|| endpoint_host(value.trim()))
            }),
        _ => None,
    }?;
    (!host.is_empty()).then(|| host.to_owned())
}

/// `host:port`, `[v6]:port`, or a bare host.
fn endpoint_host(endpoint: &str) -> &str {
    if let Some(rest) = endpoint.strip_prefix('[') {
        return rest.split(']').next().unwrap_or_default();
    }
    match endpoint.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') && port.bytes().all(|b| b.is_ascii_digit()) => {
            host
        }
        _ => endpoint,
    }
}

fn subnet(network: &Value) -> Option<String> {
    match model::AddressValue::parse(network["ip_subnet"].as_str()?).ok()? {
        model::AddressValue::Net(net) => Some(net.to_string()),
        model::AddressValue::Range(..) => None,
    }
}

fn vlan(network: &Value) -> Option<u16> {
    if network["vlan_enabled"].as_bool() == Some(false) {
        return None;
    }
    match &network["vlan"] {
        Value::Number(number) => number.as_u64().and_then(|vlan| u16::try_from(vlan).ok()),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

/// Empty means the gateway answers DNS.
fn dhcp_dns(network: &Value) -> Vec<IpAddr> {
    if network["dhcpd_dns_enabled"].as_bool() != Some(true) {
        return Vec::new();
    }
    (1..=4)
        .filter_map(|index| network[format!("dhcpd_dns_{index}")].as_str()?.parse().ok())
        .collect()
}

fn client(entry: &Value) -> Option<contract::RouterClient> {
    let text = |key: &str| entry[key].as_str().filter(|text| !text.is_empty());
    Some(contract::RouterClient {
        mac: model::Mac::parse(entry["mac"].as_str()?).ok()?,
        name: text("name").or(text("hostname")).map(str::to_owned),
        ip: text("ip").and_then(|ip| ip.parse().ok()),
        network: text("network_id").map(|id| model::NetworkId(id.to_owned())),
        wired: entry["is_wired"].as_bool().unwrap_or(false),
        online: true,
    })
}

fn rule(raw: &Value) -> Option<contract::RouterRule> {
    let id = raw["_id"].as_str()?;
    let members = sources(raw);
    let target = match &members {
        Err(summary) => contract::RuleTarget::Unsupported {
            summary: summary.clone(),
        },
        Ok(_) => {
            target(raw).unwrap_or_else(|summary| contract::RuleTarget::Unsupported { summary })
        }
    };
    Some(contract::RouterRule {
        id: Some(model::RuleId(id.to_owned())),
        name: raw["description"].as_str().unwrap_or_default().to_owned(),
        enabled: raw["enabled"].as_bool().unwrap_or(false),
        kill_switch: raw["kill_switch_enabled"].as_bool().unwrap_or(false),
        sources: members.unwrap_or(model::Members::Some {
            networks: Default::default(),
            devices: Default::default(),
        }),
        target,
        exit: model::ExitId(raw["network_id"].as_str().unwrap_or_default().to_owned()),
        revision: super::rules::revision(raw),
    })
}

fn sources(raw: &Value) -> Result<model::Members, String> {
    let (mut all, mut networks, mut devices) = (false, Vec::new(), Vec::new());
    for source in raw["target_devices"].as_array().into_iter().flatten() {
        match (source["type"].as_str(), source["network_id"].as_str()) {
            (Some("ALL_CLIENTS"), _) => all = true,
            (Some("NETWORK"), Some(id)) => networks.push(model::NetworkId(id.to_owned())),
            (Some("CLIENT"), _) => {
                let mac = source["client_mac"].as_str().or(source["mac"].as_str());
                devices.push(
                    mac.and_then(|mac| model::Mac::parse(mac).ok())
                        .ok_or("source client has an invalid MAC")?,
                );
            }
            (other, _) => return Err(format!("source type {}", other.unwrap_or("unknown"))),
        }
    }
    if all {
        return Ok(model::Members::All);
    }
    model::Members::some(networks, devices).map_err(|error| error.to_string())
}

fn target(raw: &Value) -> Result<contract::RuleTarget, String> {
    let kind = raw["matching_target"].as_str().unwrap_or_default();
    if !super::rules::supports_destination_edit(raw) {
        let regions: Vec<_> = raw["regions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        return Err(match kind {
            "REGION" => format!("regions: {}", regions.join(", ")),
            "IP" | "DOMAIN" | "INTERNET" => format!("{kind} target filtered by regions"),
            other => format!("matching target {other}"),
        });
    }
    let entries = |key: &str| raw[key].as_array().into_iter().flatten();
    match kind {
        "INTERNET" => Ok(contract::RuleTarget::Everything),
        "IP" => {
            let mut values = Vec::new();
            let mut shared: Option<model::Ports> = None;
            for entry in entries("ip_addresses") {
                let ports = ports(entry)?;
                if shared.as_ref().is_some_and(|shared| *shared != ports) {
                    return Err("addresses carry different ports".into());
                }
                shared = Some(ports);
                values.push(
                    model::AddressValue::parse(entry["ip_or_subnet"].as_str().unwrap_or_default())
                        .map_err(|error| format!("address: {error}"))?,
                );
            }
            for entry in entries("ip_ranges") {
                if !ports(entry)?.is_all() {
                    return Err("address range with ports".into());
                }
                let bound = |keys: [&str; 3]| {
                    keys.iter()
                        .find_map(|key| entry[*key].as_str())
                        .unwrap_or_default()
                };
                let range = format!(
                    "{}-{}",
                    bound(["ip_start", "start_ip", "start"]),
                    bound(["ip_stop", "end_ip", "end"])
                );
                values.push(
                    model::AddressValue::parse(&range)
                        .map_err(|error| format!("address range: {error}"))?,
                );
            }
            let ports = shared.unwrap_or_default();
            if values.is_empty() {
                return Err("IP rule without addresses".into());
            }
            if !ports.is_all()
                && values
                    .iter()
                    .any(|v| matches!(v, model::AddressValue::Range(..)))
            {
                return Err("address ranges next to ports".into());
            }
            Ok(contract::RuleTarget::Addresses { values, ports })
        }
        "DOMAIN" => {
            let mut domains = Vec::new();
            let mut shared: Option<model::Ports> = None;
            for entry in entries("domains") {
                let ports = ports(entry)?;
                if shared.as_ref().is_some_and(|shared| *shared != ports) {
                    return Err("domains carry different ports".into());
                }
                shared = Some(ports);
                domains.push(
                    entry["domain"]
                        .as_str()
                        .ok_or("domain entry without a name")?
                        .to_owned(),
                );
            }
            if domains.is_empty() {
                return Err("DOMAIN rule without domains".into());
            }
            Ok(contract::RuleTarget::RouterDomains {
                domains,
                ports: shared.unwrap_or_default(),
            })
        }
        other => Err(format!("matching target {other}")),
    }
}

fn ports(entry: &Value) -> Result<model::Ports, String> {
    let mut specs = Vec::new();
    for port in entry["ports"].as_array().into_iter().flatten() {
        let port = port.as_u64().and_then(|port| u16::try_from(port).ok());
        specs.push(model::PortSpec::One(port.ok_or("invalid port")?));
    }
    for range in entry["port_ranges"].as_array().into_iter().flatten() {
        let bound = |keys: [&str; 2]| {
            keys.iter()
                .find_map(|key| range[*key].as_u64())
                .and_then(|port| u16::try_from(port).ok())
                .ok_or("invalid port range")
        };
        specs.push(model::PortSpec::Range(
            bound(["port_start", "start"])?,
            bound(["port_stop", "end"])?,
        ));
    }
    model::Ports::new(specs).map_err(|error| error.to_string())
}
