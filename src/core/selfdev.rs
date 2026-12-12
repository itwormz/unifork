//! Which of the router's clients is the device UniFork itself runs on.
//!
//! The saved choice always wins; when nothing is saved, the router's client
//! list is matched against the machine's own MAC addresses and the local
//! address that leads to the router.

use std::{
    collections::HashSet,
    net::{IpAddr, UdpSocket},
};

use crate::{driver::RouterClient, model::Mac};

/// The machine's own facts a router client is matched against.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub macs: Vec<Mac>,
    pub ips: Vec<IpAddr>,
}

/// Where the router is reached: host and port, never a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

/// The machine's local facts, gathered from the system; tests implement it
/// with canned data.
pub trait LocalFacts: Send + Sync + 'static {
    fn gather(&self, router: &Endpoint) -> Facts;
}

/// The real system: MACs from `/sys/class/net`, the local address toward the
/// router from a connected (never used) UDP socket.
pub struct SystemFacts;

impl LocalFacts for SystemFacts {
    fn gather(&self, router: &Endpoint) -> Facts {
        Facts {
            macs: local_macs(),
            ips: local_ips(&router.host, router.port),
        }
    }
}

/// The MACs of the network interfaces, `lo` and the all-zero address skipped;
/// a missing `/sys/class/net` (macOS, containers without sysfs) gives none.
fn local_macs() -> Vec<Mac> {
    let mut macs = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return macs;
    };
    for entry in entries.flatten() {
        if entry.file_name() == "lo" {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(entry.path().join("address")) else {
            continue;
        };
        let Ok(mac) = Mac::parse(text.trim()) else {
            continue;
        };
        if mac.as_str() == "00:00:00:00:00:00" {
            continue;
        }
        if !macs.contains(&mac) {
            macs.push(mac);
        }
    }
    macs
}

/// The address the host uses toward `host:port`: a UDP `connect` only fixes
/// the route, no packet leaves. A name that does not resolve gives none.
fn local_ips(host: &str, port: u16) -> Vec<IpAddr> {
    UdpSocket::bind(("0.0.0.0", 0))
        .and_then(|socket| socket.connect((host, port)).map(|()| socket))
        .map(|socket| {
            socket
                .local_addr()
                .map(|addr| vec![addr.ip()])
                .unwrap_or_default()
        })
        .unwrap_or_default()
}

/// The client that is this machine: matched by MAC first, then by IP; among
/// several matches an online one wins, otherwise the first in `clients`.
pub fn detect_self(
    clients: &[RouterClient],
    local_macs: &[Mac],
    local_ips: &[IpAddr],
) -> Option<Mac> {
    let macs: HashSet<&Mac> = local_macs.iter().collect();
    let ips: HashSet<IpAddr> = local_ips.iter().copied().collect();
    let by_mac = clients.iter().filter(|c| macs.contains(&c.mac));
    let by_ip = clients
        .iter()
        .filter(|c| c.ip.is_some_and(|ip| ips.contains(&ip)));
    first_online(by_mac).or_else(|| first_online(by_ip))
}

fn first_online<'a>(mut matches: impl Iterator<Item = &'a RouterClient>) -> Option<Mac> {
    let mut offline = None;
    for client in matches.by_ref() {
        if client.online {
            return Some(client.mac.clone());
        }
        offline.get_or_insert_with(|| client.mac.clone());
    }
    offline
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    fn mac(text: &str) -> Mac {
        Mac::parse(text).unwrap()
    }

    fn ip(text: &str) -> IpAddr {
        IpAddr::V4(text.parse::<Ipv4Addr>().unwrap())
    }

    fn client(text: &str, ip: Option<&str>, online: bool) -> RouterClient {
        RouterClient {
            mac: mac(text),
            name: Some(text.to_string()),
            ip: ip.map(|a| a.parse().unwrap()),
            network: None,
            wired: true,
            online,
        }
    }

    #[test]
    fn matches_by_mac() {
        let clients = [client("02:00:00:00:00:01", None, true)];
        assert_eq!(
            detect_self(&clients, &[mac("02:00:00:00:00:01")], &[]),
            Some(mac("02:00:00:00:00:01"))
        );
    }

    #[test]
    fn matches_by_ip() {
        let clients = [client("02:00:00:00:00:02", Some("192.0.2.5"), true)];
        assert_eq!(
            detect_self(&clients, &[], &[ip("192.0.2.5")]),
            Some(mac("02:00:00:00:00:02"))
        );
    }

    #[test]
    fn mac_match_wins_over_ip_match() {
        let clients = [
            client("02:00:00:00:00:01", Some("192.0.2.9"), false),
            client("02:00:00:00:00:02", Some("192.0.2.5"), true),
        ];
        assert_eq!(
            detect_self(&clients, &[mac("02:00:00:00:00:01")], &[ip("192.0.2.5")]),
            Some(mac("02:00:00:00:00:01"))
        );
    }

    #[test]
    fn online_wins_within_one_kind() {
        let clients = [
            client("02:00:00:00:00:01", Some("192.0.2.5"), false),
            client("02:00:00:00:00:02", Some("192.0.2.5"), true),
        ];
        assert_eq!(
            detect_self(&clients, &[], &[ip("192.0.2.5")]),
            Some(mac("02:00:00:00:00:02"))
        );
    }

    #[test]
    fn offline_only_still_matches() {
        let clients = [client("02:00:00:00:00:01", Some("192.0.2.5"), false)];
        assert_eq!(
            detect_self(&clients, &[mac("02:00:00:00:00:01")], &[]),
            Some(mac("02:00:00:00:00:01"))
        );
    }

    #[test]
    fn nothing_matches() {
        let clients = [client("02:00:00:00:00:01", Some("192.0.2.5"), true)];
        assert_eq!(
            detect_self(&clients, &[mac("02:00:00:00:00:09")], &[ip("192.0.2.9")]),
            None
        );
        assert_eq!(detect_self(&[], &[], &[]), None);
    }

    #[test]
    fn client_without_ip_needs_a_mac() {
        let clients = [client("02:00:00:00:00:03", None, true)];
        assert_eq!(detect_self(&clients, &[], &[ip("192.0.2.5")]), None);
    }
}
