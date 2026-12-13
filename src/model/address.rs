use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    ops::ControlFlow,
};

use serde::{Deserialize, Serialize};

use super::ModelError;

/// IP network with the host bits cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IpNet {
    addr: IpAddr,
    prefix: u8,
}

impl IpNet {
    pub fn new(addr: IpAddr, prefix: u8) -> Result<IpNet, ModelError> {
        if prefix > Self::max_prefix(addr) {
            return Err(ModelError::new("invalid prefix length"));
        }
        let addr = match addr {
            IpAddr::V4(ip) => IpAddr::V4(Ipv4Addr::from(
                u32::from(ip) & u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0),
            )),
            IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from(
                u128::from(ip) & u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0),
            )),
        };
        Ok(IpNet { addr, prefix })
    }

    pub fn addr(&self) -> IpAddr {
        self.addr
    }

    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    pub fn is_host(&self) -> bool {
        self.prefix == Self::max_prefix(self.addr)
    }

    fn max_prefix(addr: IpAddr) -> u8 {
        if addr.is_ipv4() { 32 } else { 128 }
    }
}

impl fmt::Display for IpNet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.prefix)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AddressValue {
    Net(IpNet),
    Range(IpAddr, IpAddr),
}

impl AddressValue {
    /// Parses a host, a CIDR network or an `a-b` range (IPv4 or IPv6).
    pub fn parse(text: &str) -> Result<AddressValue, ModelError> {
        let text = text.trim();
        if let Some((start, stop)) = text.split_once(['-', '–']) {
            let start: IpAddr = start
                .trim()
                .parse()
                .map_err(|_| ModelError::new("invalid range start"))?;
            let stop: IpAddr = stop
                .trim()
                .parse()
                .map_err(|_| ModelError::new("invalid range end"))?;
            if start.is_ipv4() != stop.is_ipv4() || start > stop {
                return Err(ModelError::new("invalid IP range"));
            }
            return Ok(AddressValue::Range(start, stop));
        }
        let (ip, prefix) = match text.split_once('/') {
            Some((ip, prefix)) => (ip, Some(prefix)),
            None => (text, None),
        };
        let ip: IpAddr = ip
            .parse()
            .map_err(|_| ModelError::new("invalid IP address"))?;
        let prefix = match prefix {
            Some(prefix) => prefix
                .parse::<u8>()
                .map_err(|_| ModelError::new("invalid prefix length"))?,
            None if ip.is_ipv4() => 32,
            None => 128,
        };
        IpNet::new(ip, prefix).map(AddressValue::Net)
    }
}

impl fmt::Display for AddressValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AddressValue::Net(net) => net.fmt(f),
            AddressValue::Range(start, stop) => write!(f, "{start}-{stop}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PortSpec {
    One(u16),
    Range(u16, u16),
}

/// Destination ports; an empty list means all ports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ports(Vec<PortSpec>);

impl Ports {
    pub fn new(specs: Vec<PortSpec>) -> Result<Ports, ModelError> {
        for spec in &specs {
            match *spec {
                PortSpec::One(0) | PortSpec::Range(0, _) | PortSpec::Range(_, 0) => {
                    return Err(ModelError::new("invalid port"));
                }
                PortSpec::Range(start, stop) if start > stop => {
                    return Err(ModelError::new("invalid port range"));
                }
                _ => {}
            }
        }
        Ok(Ports(specs))
    }

    /// Parses `443, 8000-8010`; blank input means all ports.
    pub fn parse(text: &str) -> Result<Ports, ModelError> {
        let port = |text: &str| {
            text.trim()
                .parse::<u16>()
                .map_err(|_| ModelError::new("invalid port"))
        };
        let mut specs = Vec::new();
        for word in text.split(',').map(str::trim).filter(|w| !w.is_empty()) {
            specs.push(match word.split_once('-') {
                Some((start, stop)) => PortSpec::Range(port(start)?, port(stop)?),
                None => PortSpec::One(port(word)?),
            });
        }
        Ports::new(specs)
    }

    pub fn specs(&self) -> &[PortSpec] {
        &self.0
    }

    pub fn is_all(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether some port is in both.
    pub fn overlaps(&self, other: &Ports) -> bool {
        let bounds = |spec: &PortSpec| match *spec {
            PortSpec::One(port) => (port, port),
            PortSpec::Range(start, stop) => (start, stop),
        };
        self.is_all()
            || other.is_all()
            || self.0.iter().any(|a| {
                let (a0, a1) = bounds(a);
                other.0.iter().any(|b| {
                    let (b0, b1) = bounds(b);
                    a0 <= b1 && b0 <= a1
                })
            })
    }
}

impl fmt::Display for Ports {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, spec) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(",")?;
            }
            match spec {
                PortSpec::One(port) => write!(f, "{port}")?,
                PortSpec::Range(start, stop) => write!(f, "{start}-{stop}")?,
            }
        }
        Ok(())
    }
}

/// Closed interval of addresses of one family, as integers.
#[derive(Clone, Copy)]
pub(super) struct Span {
    pub(super) v4: bool,
    pub(super) low: u128,
    pub(super) high: u128,
}

impl Span {
    pub(super) fn of(value: &AddressValue) -> Option<Span> {
        match value {
            AddressValue::Net(net) => Some(Span::net(net)),
            AddressValue::Range(a, b) => {
                let (a, b) = (Span::host(*a), Span::host(*b));
                (a.v4 == b.v4).then(|| Span {
                    v4: a.v4,
                    low: a.low.min(b.low),
                    high: a.high.max(b.high),
                })
            }
        }
    }

    pub(super) fn host(addr: IpAddr) -> Span {
        let (v4, bits) = match addr {
            IpAddr::V4(ip) => (true, u128::from(u32::from(ip))),
            IpAddr::V6(ip) => (false, u128::from(ip)),
        };
        Span {
            v4,
            low: bits,
            high: bits,
        }
    }

    pub(super) fn net(net: &IpNet) -> Span {
        let host = Span::host(net.addr());
        let width: u32 = if host.v4 { 32 } else { 128 };
        let host_bits = width - u32::from(net.prefix());
        // The net keeps its host bits cleared, so `low` is already the start.
        let tail = u128::MAX.checked_shr(128 - host_bits).unwrap_or(0);
        Span {
            v4: host.v4,
            low: host.low,
            high: host.low | tail,
        }
    }

    pub(super) fn intersects(&self, other: &Span) -> bool {
        self.v4 == other.v4 && self.low <= other.high && other.low <= self.high
    }

    pub(super) fn within(&self, outer: &Span) -> bool {
        self.v4 == outer.v4 && outer.low <= self.low && self.high <= outer.high
    }

    /// Whether the span holds more addresses than a net of `prefix` would.
    pub(super) fn wider_than(&self, prefix: u8) -> bool {
        let width: u32 = if self.v4 { 32 } else { 128 };
        let limit = 1u128
            .checked_shl(width.saturating_sub(u32::from(prefix)))
            .unwrap_or(u128::MAX);
        self.high - self.low >= limit
    }
}

/// The addresses `a` and `b` both hold, if any: one of them when it lies
/// within the other, else the range they share.
pub fn shared(a: &AddressValue, b: &AddressValue) -> Option<AddressValue> {
    let (x, y) = (Span::of(a)?, Span::of(b)?);
    if !x.intersects(&y) {
        return None;
    }
    if x.within(&y) {
        return Some(a.clone());
    }
    if y.within(&x) {
        return Some(b.clone());
    }
    let ip = |bits: u128| match x.v4 {
        // An IPv4 span holds 32-bit values only.
        true => IpAddr::from(std::net::Ipv4Addr::from(bits as u32)),
        false => IpAddr::from(std::net::Ipv6Addr::from(bits)),
    };
    Some(AddressValue::Range(
        ip(x.low.max(y.low)),
        ip(x.high.min(y.high)),
    ))
}

/// Calls `each(i, j)` for the pairs where `a[i]` and `b[j]` hold an address
/// in common, until it breaks. One sweep over both lists by start keeps the
/// spans of each that are still open: a span starting meets every open one
/// of the other list, and spans that ended are dropped, so the work goes
/// with the pairs found, not with what a broad span keeps in reach.
pub fn overlapping_pairs(
    a: &[AddressValue],
    b: &[AddressValue],
    mut each: impl FnMut(usize, usize) -> ControlFlow<()>,
) {
    let spans = |values: &[AddressValue], from_a: bool| {
        values
            .iter()
            .enumerate()
            .filter_map(|(i, value)| Some((Span::of(value)?, i, from_a)))
            .collect::<Vec<_>>()
    };
    let mut starts = spans(a, true);
    starts.extend(spans(b, false));
    starts.sort_by_key(|(span, ..)| (span.v4, span.low));
    // The spans of each list that started, with their place in it.
    let (mut open_a, mut open_b) = (Vec::<(Span, usize)>::new(), Vec::<(Span, usize)>::new());
    for (span, index, from_a) in starts {
        let start = (span.v4, span.low);
        let (own, other) = match from_a {
            true => (&mut open_a, &mut open_b),
            false => (&mut open_b, &mut open_a),
        };
        // An open span of the other list started no later than this one;
        // one that has not ended by its start holds that start too.
        other.retain(|(open, _)| (open.v4, open.high) >= start);
        for (_, other_index) in other.iter() {
            let (i, j) = match from_a {
                true => (index, *other_index),
                false => (*other_index, index),
            };
            if each(i, j).is_break() {
                return;
            }
        }
        own.push((span, index));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_are_the_addresses_held_in_common() {
        let values = |texts: &[&str]| -> Vec<AddressValue> {
            texts
                .iter()
                .map(|t| AddressValue::parse(t).unwrap())
                .collect()
        };
        let pairs = |a: &[&str], b: &[&str]| {
            let mut found = Vec::new();
            overlapping_pairs(&values(a), &values(b), |i, j| {
                found.push((i, j));
                ControlFlow::Continue(())
            });
            found.sort();
            found
        };
        // A broad span of one list and hosts of both.
        let a = ["10.128.0.1", "10.0.0.2", "192.0.2.1", "2001:db8::1"];
        let b = ["10.0.0.0/8", "10.0.0.1", "10.0.0.2", "2001:db8::/32"];
        assert_eq!(pairs(&a, &b), [(0, 0), (1, 0), (1, 2), (3, 3)]);
        assert_eq!(
            pairs(&b, &a),
            [(0, 0), (0, 1), (2, 1), (3, 3)],
            "either way round"
        );
        assert_eq!(
            pairs(&["10.0.0.1-10.0.0.9"], &["10.0.0.9", "10.0.0.10"]),
            [(0, 0)]
        );

        let mut calls = 0;
        overlapping_pairs(&values(&a), &values(&b), |_, _| {
            calls += 1;
            ControlFlow::Break(())
        });
        assert_eq!(calls, 1, "a break stops the sweep");
    }

    #[test]
    fn what_two_addresses_share() {
        let value = |text| AddressValue::parse(text).unwrap();
        let shared = |a, b| shared(&value(a), &value(b)).map(|v| v.to_string());
        assert_eq!(
            shared("11.5.0.0/24", "11.5.0.7"),
            Some("11.5.0.7/32".into())
        );
        assert_eq!(
            shared("11.5.0.7", "11.5.0.0/24"),
            Some("11.5.0.7/32".into())
        );
        assert_eq!(
            shared("11.5.0.0/24", "11.5.0.0/24"),
            Some("11.5.0.0/24".into())
        );
        assert_eq!(
            shared("11.5.0.0-11.5.0.9", "11.5.0.5-11.5.0.20"),
            Some("11.5.0.5-11.5.0.9".into())
        );
        assert_eq!(
            shared("2001:db8::/127", "2001:db8::1-2001:db8::5"),
            Some("2001:db8::1-2001:db8::1".into())
        );
        assert_eq!(shared("11.5.0.0/24", "11.5.1.0/24"), None);
    }

    #[test]
    fn address_parses_cidr_range_and_host() {
        assert_eq!(
            AddressValue::parse("192.0.2.7").unwrap().to_string(),
            "192.0.2.7/32"
        );
        assert_eq!(
            AddressValue::parse("192.0.2.9/24").unwrap().to_string(),
            "192.0.2.0/24"
        );
        assert_eq!(
            AddressValue::parse("192.0.2.1-192.0.2.10")
                .unwrap()
                .to_string(),
            "192.0.2.1-192.0.2.10"
        );
        assert!(AddressValue::parse("192.0.2.10-192.0.2.1").is_err());
        assert!(AddressValue::parse("192.0.2.0/33").is_err());
    }

    #[test]
    fn address_handles_ipv6_and_zero_prefix() {
        assert_eq!(
            AddressValue::parse("2001:db8::1").unwrap().to_string(),
            "2001:db8::1/128"
        );
        assert_eq!(
            AddressValue::parse("2001:db8::1/32").unwrap().to_string(),
            "2001:db8::/32"
        );
        assert_eq!(
            AddressValue::parse("192.0.2.9/0").unwrap().to_string(),
            "0.0.0.0/0"
        );
        assert!(AddressValue::parse("192.0.2.1-2001:db8::1").is_err());
        assert!(AddressValue::parse("nope").is_err());
    }

    #[test]
    fn ports_parse_list() {
        assert_eq!(
            Ports::parse("443, 8000-8010").unwrap().to_string(),
            "443,8000-8010"
        );
        assert!(Ports::parse("").unwrap().is_all());
        assert!(Ports::parse("0").is_err());
        assert!(Ports::parse("9-8").is_err());
        assert!(Ports::parse("70000").is_err());
    }

    #[test]
    fn ports_overlap_when_a_port_is_in_both() {
        let ports = |text: &str| Ports::parse(text).unwrap();
        for (a, b, both) in [
            ("", "443", true),
            ("443", "", true),
            ("443", "443", true),
            ("443", "80", false),
            ("8000-8010", "8010", true),
            ("8000-8010", "7999", false),
            ("8000-8010", "8011-9000", false),
            ("80, 8000-8010", "7000-8000", true),
            ("80, 443", "22, 8080", false),
        ] {
            assert_eq!(ports(a).overlaps(&ports(b)), both, "{a:?} and {b:?}");
            assert_eq!(ports(b).overlaps(&ports(a)), both, "{b:?} and {a:?}");
        }
    }
}
