//! Reading dynamic destination sources: list parsing, domain normalization, address
//! aggregation and the source config that versions are kept under.

use std::net::IpAddr;

use aws_lc_rs::digest;
use serde::Serialize;

use crate::model::{AddressValue, Destination, DestinationKind, IpNet, ModelError};

const COMMENT_MARKS: [char; 3] = ['#', ';', '!'];

/// Result of reading a downloaded list; every non-empty line lands in exactly one place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedList {
    pub addresses: Vec<AddressValue>,
    pub domains: Vec<String>,
    /// `(1-based line, text, reason)`.
    pub rejected: Vec<(usize, String, String)>,
}

/// Reads hosts-format, plain domain, IP, CIDR and range lines.
pub fn parse_list(text: &str) -> ParsedList {
    let mut parsed = ParsedList::default();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.split(COMMENT_MARKS).next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let fail = |parsed: &mut ParsedList| {
            parsed.rejected.push((
                index + 1,
                line.to_string(),
                "not an address or a domain".to_string(),
            ));
        };
        match words.as_slice() {
            [only] => {
                if let Ok(value) = AddressValue::parse(only) {
                    parsed.addresses.push(value);
                } else if let Some(domain) = list_domain(only) {
                    parsed.domains.push(domain);
                } else {
                    fail(&mut parsed);
                }
            }
            [ip, hosts @ ..] if ip.parse::<IpAddr>().is_ok() => {
                let domains: Option<Vec<String>> = hosts.iter().map(|h| list_domain(h)).collect();
                match domains {
                    Some(domains) => parsed.domains.extend(domains),
                    None => fail(&mut parsed),
                }
            }
            _ => fail(&mut parsed),
        }
    }
    parsed
}

fn list_domain(word: &str) -> Option<String> {
    let base = word
        .strip_prefix("*.")
        .or_else(|| word.strip_prefix('.'))
        .unwrap_or(word);
    normalize_domain(base).ok()
}

/// IDNA to ASCII, lowercase, no trailing dot; 1-63 characters per label, at most 253 in all,
/// at least one dot, and a non-numeric last label (so `256.1.1.1` is not a domain).
pub fn normalize_domain(text: &str) -> Result<String, ModelError> {
    let trimmed = text.trim().trim_end_matches('.');
    let domain =
        idna::domain_to_ascii_strict(trimmed).map_err(|_| ModelError::new("invalid domain"))?;
    let labels: Vec<&str> = domain.split('.').collect();
    let well_formed = domain.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| (1..=63).contains(&l.len()))
        && !labels[labels.len() - 1].bytes().all(|b| b.is_ascii_digit());
    if well_formed {
        Ok(domain)
    } else {
        Err(ModelError::new("invalid domain"))
    }
}

/// Drops duplicates and nested networks, merges adjacent networks of equal length into their
/// parent prefix. Ranges stay as they are, minus duplicates. Networks come first.
pub fn aggregate(values: Vec<AddressValue>) -> Vec<AddressValue> {
    let mut nets = Vec::new();
    let mut ranges = Vec::new();
    for value in values {
        match value {
            AddressValue::Net(net) => nets.push(net),
            range => ranges.push(range),
        }
    }
    ranges.sort();
    ranges.dedup();
    let (v4, v6): (Vec<_>, Vec<_>) = nets.into_iter().partition(|n| n.addr().is_ipv4());
    let mut out: Vec<AddressValue> = merge_family(v4)
        .into_iter()
        .chain(merge_family(v6))
        .map(AddressValue::Net)
        .collect();
    out.extend(ranges);
    out
}

/// Networks of one address family.
fn merge_family(mut nets: Vec<IpNet>) -> Vec<IpNet> {
    // Aligned networks either nest or are disjoint, so sorting by (start, prefix) puts a
    // container right before everything it holds.
    nets.sort();
    let mut stack: Vec<IpNet> = Vec::new();
    for net in nets {
        if stack.last().is_some_and(|top| covers(top, &net)) {
            continue;
        }
        let mut current = net;
        while let Some(parent) = stack.last().and_then(|top| sibling_parent(top, &current)) {
            stack.pop();
            current = parent;
            // The merged network may now cover earlier, smaller ones.
            while stack.last().is_some_and(|top| covers(&current, top)) {
                stack.pop();
            }
        }
        stack.push(current);
    }
    stack
}

fn covers(outer: &IpNet, inner: &IpNet) -> bool {
    outer.prefix() <= inner.prefix()
        && IpNet::new(inner.addr(), outer.prefix()).as_ref() == Ok(outer)
}

/// The common parent when `low` and `high` are the two halves of one network.
fn sibling_parent(low: &IpNet, high: &IpNet) -> Option<IpNet> {
    if low.prefix() != high.prefix() || low.prefix() == 0 {
        return None;
    }
    let parent = IpNet::new(low.addr(), low.prefix() - 1).ok()?;
    (low != high && covers(&parent, high)).then_some(parent)
}

/// The part of a destination that decides which addresses it yields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceConfig {
    pub kind: DestinationKind,
    pub domains: Vec<String>,
    pub list_url: Option<String>,
    pub resolvers: Vec<IpAddr>,
    pub internal: bool,
}

impl SourceConfig {
    /// `None` for kinds whose addresses do not come from a source.
    pub fn of(destination: &Destination) -> Option<SourceConfig> {
        match destination.kind {
            DestinationKind::Domains | DestinationKind::List => Some(SourceConfig {
                kind: destination.kind,
                domains: destination.domains.clone(),
                list_url: destination.list_url.clone(),
                resolvers: destination.resolvers.clone(),
                internal: destination.internal,
            }),
            DestinationKind::RouterDomains
            | DestinationKind::Addresses
            | DestinationKind::Everything => None,
        }
    }

    /// SHA-256 hex of the canonical JSON; the order of domains does not matter.
    pub fn hash(&self) -> String {
        let mut canonical = self.clone();
        canonical.domains.sort();
        let json = serde_json::to_vec(&canonical).expect("plain data serializes");
        digest::digest(&digest::SHA256, &json)
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DestinationId, Ports};

    fn net(text: &str) -> AddressValue {
        AddressValue::parse(text).unwrap()
    }

    #[test]
    fn hosts_line_yields_domain_not_ip() {
        let parsed = parse_list("0.0.0.0 ads.example.com");
        assert_eq!(parsed.domains, ["ads.example.com"]);
        assert!(parsed.addresses.is_empty());
        assert!(parsed.rejected.is_empty());
    }

    #[test]
    fn mixed_list_parses_each_format() {
        let text = "# one\n; two\n! three\n\n192.0.2.0/24\n198.51.100.1-198.51.100.9\n\
                    example.com # tail\n*.example.net\n.example.org\n:: blocked.example.com\n";
        let parsed = parse_list(text);
        assert_eq!(
            parsed.addresses,
            [net("192.0.2.0/24"), net("198.51.100.1-198.51.100.9")]
        );
        assert_eq!(
            parsed.domains,
            [
                "example.com",
                "example.net",
                "example.org",
                "blocked.example.com"
            ]
        );
        assert!(parsed.rejected.is_empty());
    }

    #[test]
    fn garbage_line_is_rejected_with_line_number() {
        let parsed = parse_list("example.com\n<html>\n");
        assert_eq!(parsed.domains, ["example.com"]);
        assert_eq!(parsed.rejected.len(), 1);
        assert_eq!(parsed.rejected[0].0, 2);
        assert_eq!(parsed.rejected[0].1, "<html>");
    }

    #[test]
    fn unicode_domain_becomes_punycode() {
        assert_eq!(
            normalize_domain("пример.рф.").unwrap(),
            "xn--e1afmkfd.xn--p1ai"
        );
        assert_eq!(normalize_domain("Example.COM").unwrap(), "example.com");
    }

    #[test]
    fn domain_limits_are_enforced() {
        assert!(normalize_domain("localhost").is_err());
        assert!(normalize_domain("a..example.com").is_err());
        assert!(normalize_domain("256.1.1.1").is_err());
        assert!(normalize_domain(&format!("{}.com", "a".repeat(64))).is_err());
        assert!(normalize_domain(&format!("{}.com", "a".repeat(63))).is_ok());
        let long = format!("{}.com", vec!["a".repeat(60); 5].join("."));
        assert!(normalize_domain(&long).is_err());
    }

    #[test]
    fn aggregate_merges_adjacent_and_nested() {
        let merged = aggregate(vec![
            net("192.0.2.0/25"),
            net("192.0.2.128/25"),
            net("192.0.2.7/32"),
        ]);
        assert_eq!(merged, [net("192.0.2.0/24")]);
    }

    #[test]
    fn aggregate_cascades_and_keeps_ranges_and_families() {
        let merged = aggregate(vec![
            net("198.51.100.0/26"),
            net("198.51.100.64/26"),
            net("198.51.100.128/25"),
            net("198.51.100.1-198.51.100.9"),
            net("198.51.100.1-198.51.100.9"),
            net("2001:db8::/33"),
            net("2001:db8:8000::/33"),
            net("203.0.113.1/32"),
            net("203.0.113.1/32"),
        ]);
        assert_eq!(
            merged,
            [
                net("198.51.100.0/24"),
                net("203.0.113.1/32"),
                net("2001:db8::/32"),
                net("198.51.100.1-198.51.100.9"),
            ]
        );
    }

    #[test]
    fn aggregate_does_not_merge_unaligned_neighbours() {
        let merged = aggregate(vec![net("192.0.2.128/25"), net("193.0.2.0/25")]);
        assert_eq!(merged.len(), 2);
        let merged = aggregate(vec![net("192.0.2.64/26"), net("192.0.2.128/26")]);
        assert_eq!(merged.len(), 2);
    }

    fn destination(kind: DestinationKind, domains: &[&str]) -> Destination {
        Destination {
            id: DestinationId(1),
            name: "d".into(),
            kind,
            domains: domains.iter().map(|d| d.to_string()).collect(),
            list_url: None,
            ports: Ports::default(),
            resolvers: vec![],
            internal: false,
            read_only: None,
            groups: Default::default(),
            exits: Vec::new(),
            enabled: true,
            kill_switch: false,
        }
    }

    #[test]
    fn config_hash_ignores_domain_order() {
        let a = SourceConfig::of(&destination(
            DestinationKind::Domains,
            &["example.com", "example.net"],
        ))
        .unwrap();
        let b = SourceConfig::of(&destination(
            DestinationKind::Domains,
            &["example.net", "example.com"],
        ))
        .unwrap();
        let c = SourceConfig::of(&destination(DestinationKind::Domains, &["example.org"])).unwrap();
        assert_eq!(a.hash(), b.hash());
        assert_ne!(a.hash(), c.hash());
        assert_eq!(a.hash().len(), 64);
    }

    #[test]
    fn static_kinds_have_no_source() {
        assert!(SourceConfig::of(&destination(DestinationKind::Addresses, &[])).is_none());
        assert!(SourceConfig::of(&destination(DestinationKind::Everything, &[])).is_none());
    }
}
