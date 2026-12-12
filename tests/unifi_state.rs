use serde_json::Value;
use unifork::{
    driver::{
        DriverError, ExitKind, ExitStatus, RouterExit, RouterRule, RouterState, RuleTarget,
        unifi::{Config, check_editable, patch_rule, state_from_responses},
    },
    model::{Members, NetworkId},
};

fn fixture(text: &str) -> Vec<Value> {
    serde_json::from_str(text).unwrap()
}

fn routes() -> Vec<Value> {
    fixture(include_str!("fixtures/unifi/trafficroutes.json"))
}

fn state() -> RouterState {
    state_from_responses(
        &fixture(include_str!("fixtures/unifi/networkconf.json")),
        &fixture(include_str!("fixtures/unifi/clients.json")),
        &routes(),
        &fixture(include_str!("fixtures/unifi/vpn_connections.json")),
        &fixture(include_str!("fixtures/unifi/devices.json")),
    )
}

fn exit<'a>(state: &'a RouterState, id: &str) -> &'a RouterExit {
    state.exits.iter().find(|exit| exit.id.0 == id).unwrap()
}

fn rule<'a>(state: &'a RouterState, id: &str) -> &'a RouterRule {
    state
        .rules
        .iter()
        .find(|rule| rule.id.as_ref().is_some_and(|rule_id| rule_id.0 == id))
        .unwrap()
}

#[test]
fn maps_exits_with_status_and_kind() {
    let state = state();
    let exits: Vec<_> = state
        .exits
        .iter()
        .map(|exit| {
            (
                exit.name.as_str(),
                exit.kind.clone(),
                exit.enabled,
                exit.status,
            )
        })
        .collect();
    assert_eq!(
        exits,
        [
            ("WAN A", ExitKind::Wan, true, ExitStatus::Unknown),
            ("WAN B", ExitKind::Wan, true, ExitStatus::Unknown),
            ("VPN One", ExitKind::WireGuard, true, ExitStatus::Connected),
            (
                "VPN Two",
                ExitKind::WireGuard,
                false,
                ExitStatus::Disconnected
            ),
            ("VPN Three", ExitKind::OpenVpn, true, ExitStatus::Unknown),
        ]
    );
}

#[test]
fn maps_dhcp_dns_or_gateway() {
    let state = state();
    assert_eq!(state.networks.len(), 5);
    for network in &state.networks {
        assert!(network.local);
        let expected: Vec<std::net::IpAddr> = if network.name == "Office" {
            vec!["192.0.2.53".parse().unwrap()]
        } else {
            vec![]
        };
        assert_eq!(network.dhcp_dns, expected, "{}", network.name);
    }
    let guests = state.networks.iter().find(|n| n.name == "Guests").unwrap();
    assert_eq!(guests.subnet.as_deref(), Some("198.51.100.0/24"));
    assert_eq!(guests.vlan, Some(20));
}

#[test]
fn maps_clients() {
    let state = state();
    assert_eq!(state.clients.len(), 4);
    let names: Vec<_> = state.clients.iter().map(|c| c.name.as_deref()).collect();
    assert_eq!(
        names,
        [Some("Laptop A"), Some("printer-b"), None, Some("Sensor D")]
    );
    assert!(state.clients.iter().all(|client| client.online));
    assert!(state.clients[1].wired);
    assert_eq!(
        state.clients[0].network,
        Some(NetworkId("lan-office".into()))
    );
}

#[test]
fn maps_rule_targets_and_sources() {
    let state = state();
    assert_eq!(state.rules.len(), 6);
    let count =
        |pred: fn(&RuleTarget) -> bool| state.rules.iter().filter(|r| pred(&r.target)).count();
    assert_eq!(count(|t| matches!(t, RuleTarget::Addresses { .. })), 3);
    assert_eq!(count(|t| matches!(t, RuleTarget::RouterDomains { .. })), 1);
    assert_eq!(count(|t| matches!(t, RuleTarget::Everything)), 1);
    let unsupported = rule(&state, "rule-region");
    assert!(
        matches!(&unsupported.target, RuleTarget::Unsupported { summary } if !summary.is_empty())
    );
    assert_eq!(unsupported.sources, Members::All);

    let first = rule(&state, "rule-ip-1");
    assert_eq!(first.exit.0, "vpn-one");
    assert!(first.enabled && first.kill_switch);
    assert!(
        matches!(&first.sources, Members::Some { networks, devices } if networks.len() == 4 && devices.is_empty())
    );
    assert!(
        matches!(&first.target, RuleTarget::Addresses { values, ports } if values.len() == 2 && ports.to_string() == "443")
    );
    let internet = rule(&state, "rule-internet");
    assert!(
        matches!(&internet.sources, Members::Some { networks, devices } if networks.len() == 1 && devices.len() == 1)
    );
}

#[test]
fn bad_entry_makes_rule_unsupported_not_shorter() {
    let mut routes = routes();
    routes[0]["ip_addresses"][1]["ip_or_subnet"] = "not-an-ip".into();
    let state = state_from_responses(&[], &[], &routes, &[], &[]);
    assert!(matches!(
        state.rules[0].target,
        RuleTarget::Unsupported { .. }
    ));
}

#[test]
fn empty_ip_rule_is_unsupported_not_everything() {
    let mut routes = routes();
    routes[0]["ip_addresses"] = Value::Array(vec![]);
    let state = state_from_responses(&[], &[], &routes, &[], &[]);
    assert!(matches!(
        state.rules[0].target,
        RuleTarget::Unsupported { .. }
    ));
}

#[test]
fn update_payload_preserves_unknown_fields() {
    let routes = routes();
    let state = state();
    let mut changed = rule(&state, "rule-ip-1").clone();
    changed.name = "Renamed".into();
    changed.enabled = false;
    let body = patch_rule(&routes[0], &changed);
    assert_eq!(body["x_future"], 1);
    assert_eq!(body["description"], "Renamed");
    assert_eq!(body["enabled"], false);
    assert_eq!(body["_id"], "rule-ip-1");
}

#[test]
fn unchanged_rule_patches_to_identical_payload() {
    let routes = routes();
    let state = state();
    for raw in &routes {
        let mapped = rule(&state, raw["_id"].as_str().unwrap());
        if matches!(mapped.target, RuleTarget::Unsupported { .. }) {
            continue;
        }
        assert_eq!(&patch_rule(raw, mapped), raw, "{}", raw["_id"]);
    }
}

#[test]
fn patch_changes_exit_and_clears_next_hop_only_then() {
    let routes = routes();
    let state = state();
    let mut moved = rule(&state, "rule-ip-1").clone();
    let mut raw = routes[0].clone();
    raw["next_hop"] = "192.0.2.1".into();
    assert_eq!(patch_rule(&raw, &moved)["next_hop"], "192.0.2.1");
    moved.exit.0 = "wan-a".into();
    let body = patch_rule(&raw, &moved);
    assert_eq!(body["network_id"], "wan-a");
    assert_eq!(body["next_hop"], "");
}

#[test]
fn missing_vpn_telemetry_leaves_every_exit_unknown() {
    // `read_state` passes an empty slice when the vpn/connections fetch fails,
    // so this pure mapping covers the fallback.
    let state = state_from_responses(
        &fixture(include_str!("fixtures/unifi/networkconf.json")),
        &[],
        &[],
        &[],
        &[],
    );
    assert_eq!(state.exits.len(), 5);
    assert!(
        state
            .exits
            .iter()
            .all(|exit| exit.status == ExitStatus::Unknown)
    );
}

#[test]
fn region_filtered_rules_are_not_editable() {
    let routes = routes();
    assert_eq!(check_editable(&routes[0]), Ok(()));
    assert!(matches!(
        check_editable(&routes[5]),
        Err(DriverError::Unsupported(_))
    ));
    let mut filtered = routes[0].clone();
    filtered["regions"] = serde_json::json!(["XX"]);
    assert!(matches!(
        check_editable(&filtered),
        Err(DriverError::Unsupported(_))
    ));
}

#[test]
fn rejects_plain_http_and_unsafe_site_segments() {
    assert!(Config::new("http://gateway.example", "default", "token").is_err());
    assert!(Config::new("https://gateway.example", "../other", "token").is_err());
    assert!(Config::new("https://gateway.example", "default", "token").is_ok());
}

fn ips(texts: &[&str]) -> Vec<std::net::IpAddr> {
    texts.iter().map(|text| text.parse().unwrap()).collect()
}

#[test]
fn wan_exit_has_addresses() {
    let state = state();
    // Live address from the gateway interface report.
    assert_eq!(exit(&state, "wan-a").addresses, ips(&["198.51.100.7"]));
    // Static address from the network configuration.
    assert_eq!(exit(&state, "wan-b").addresses, ips(&["203.0.113.9"]));
    assert_eq!(exit(&state, "wan-a").peer, None);
}

#[test]
fn wireguard_exit_has_peer() {
    let state = state();
    assert_eq!(
        exit(&state, "vpn-one").peer.as_deref(),
        Some("vpn.example.com")
    );
    assert!(exit(&state, "vpn-one").addresses.is_empty());
    assert_eq!(exit(&state, "vpn-two").peer, None);
}

#[test]
fn openvpn_peer_from_remote() {
    // The first `remote` line wins; the port and protocol are dropped.
    assert_eq!(
        state()
            .exits
            .iter()
            .find(|e| e.id.0 == "vpn-three")
            .unwrap()
            .peer
            .as_deref(),
        Some("ovpn.example.com")
    );
}

#[test]
fn missing_fields_give_empty_not_error() {
    let state = state_from_responses(
        &fixture(include_str!("fixtures/unifi/networkconf.json")),
        &[],
        &[],
        &[],
        &[],
    );
    // Without the device report only the static WAN address remains.
    assert!(exit(&state, "wan-a").addresses.is_empty());
    assert_eq!(exit(&state, "wan-b").addresses, ips(&["203.0.113.9"]));
}

#[test]
fn vpn_server_ip_comes_from_connections() {
    let connections: Vec<Value> = serde_json::from_value(serde_json::json!([
        {"network_id": "vpn-one", "status": "CONNECTED", "remote_ip": "198.51.100.7"},
        {"network_id": "wan-a", "status": "CONNECTED", "remote_ip": "198.51.100.8"},
        {"network_id": "vpn-two", "status": "DISCONNECTED", "remote_ip": "not an address"}
    ]))
    .unwrap();
    let state = state_from_responses(
        &fixture(include_str!("fixtures/unifi/networkconf.json")),
        &[],
        &[],
        &connections,
        &[],
    );
    assert_eq!(
        exit(&state, "vpn-one").server,
        Some("198.51.100.7".parse().unwrap())
    );
    // The configured peer stays next to it.
    assert_eq!(
        exit(&state, "vpn-one").peer.as_deref(),
        Some("vpn.example.com")
    );
    assert_eq!(exit(&state, "vpn-two").server, None);
    assert_eq!(exit(&state, "wan-a").server, None);
}
