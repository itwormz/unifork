//! Guards that keep unsafe addresses out of dynamic destinations.

use std::net::IpAddr;

use crate::model::{AddressValue, DropReason, Dropped, IpNet, Origin};

/// What the router and its surroundings forbid, and how strict to be.
#[derive(Debug, Clone)]
pub struct GuardContext {
    pub lan: Vec<IpNet>,
    pub router: Vec<IpAddr>,
    pub exit_peers: Vec<IpAddr>,
    pub resolvers: Vec<IpAddr>,
    /// Shortest allowed IPv4 prefix; anything wider is too wide.
    pub widest_v4: u8,
    /// Shortest allowed IPv6 prefix.
    pub widest_v6: u8,
    /// Private addresses are kept when the destination is internal.
    pub internal: bool,
    /// Reserved ranges that stay allowed; only tests fill it.
    pub reserved_allowed: Vec<IpNet>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub value: AddressValue,
    pub origin: Origin,
}

/// Closed interval of addresses of one family, as integers.
#[derive(Clone, Copy)]
struct Span {
    v4: bool,
    low: u128,
    high: u128,
}

impl Span {
    fn of(value: &AddressValue) -> Option<Span> {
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

    fn host(addr: IpAddr) -> Span {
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

    fn net(net: &IpNet) -> Span {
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

    fn intersects(&self, other: &Span) -> bool {
        self.v4 == other.v4 && self.low <= other.high && other.low <= self.high
    }

    fn within(&self, outer: &Span) -> bool {
        self.v4 == outer.v4 && outer.low <= self.low && self.high <= outer.high
    }

    /// Whether the span holds more addresses than a net of `prefix` would.
    fn wider_than(&self, prefix: u8) -> bool {
        let width: u32 = if self.v4 { 32 } else { 128 };
        let limit = 1u128
            .checked_shl(width.saturating_sub(u32::from(prefix)))
            .unwrap_or(u128::MAX);
        self.high - self.low >= limit
    }
}

fn nets(texts: &[&str]) -> Vec<Span> {
    texts
        .iter()
        .map(|text| match AddressValue::parse(text) {
            Ok(AddressValue::Net(net)) => Span::net(&net),
            _ => unreachable!("built-in table holds only valid nets: {text}"),
        })
        .collect()
}

/// Special-use ranges that never belong to a destination, grouped by the
/// reason given when an address touches them. Earlier entries win.
/// Private and reserved ranges are separate: they depend on the context.
fn special_use() -> Vec<(DropReason, Vec<Span>)> {
    vec![
        (
            DropReason::Unroutable,
            // "This network", the broadcast address, the unspecified address.
            nets(&["0.0.0.0/8", "255.255.255.255/32", "::/128"]),
        ),
        (DropReason::Loopback, nets(&["127.0.0.0/8", "::1/128"])),
        (DropReason::Multicast, nets(&["224.0.0.0/4", "ff00::/8"])),
        (
            DropReason::LinkLocal,
            nets(&["169.254.0.0/16", "fe80::/10"]),
        ),
    ]
}

fn private_nets() -> Vec<Span> {
    // RFC 1918, carrier-grade NAT (RFC 6598), unique local (RFC 4193).
    nets(&[
        "10.0.0.0/8",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "100.64.0.0/10",
        "fc00::/7",
    ])
}

fn reserved_nets() -> Vec<Span> {
    nets(&[
        "192.0.0.0/24",    // IETF protocol assignments
        "192.0.2.0/24",    // TEST-NET-1
        "192.88.99.0/24",  // deprecated 6to4 relay anycast
        "198.18.0.0/15",   // benchmarking
        "198.51.100.0/24", // TEST-NET-2
        "203.0.113.0/24",  // TEST-NET-3
        "240.0.0.0/4",     // future use (the broadcast address is Unroutable)
        "::/3",            // outside global unicast, low end (incl. mapped, NAT64)
        "4000::/2",
        "8000::/1",
        "2001::/23",     // IETF protocol assignments, Teredo
        "2001:db8::/32", // documentation
        "2002::/16",     // 6to4
        "3fff::/20",     // documentation
    ])
}

fn host_spans(addrs: &[IpAddr]) -> Vec<Span> {
    addrs.iter().map(|addr| Span::host(*addr)).collect()
}

/// The ranges a context forbids, built once per `guard` call.
struct Forbidden {
    special: Vec<(DropReason, Vec<Span>)>,
    by_owner: Vec<(DropReason, Vec<Span>)>,
    /// Empty when the destination is internal.
    private: Vec<Span>,
    reserved: Vec<Span>,
    allowed: Vec<Span>,
    widest_v4: u8,
    widest_v6: u8,
}

impl Forbidden {
    fn of(ctx: &GuardContext) -> Forbidden {
        Forbidden {
            special: special_use(),
            by_owner: vec![
                (
                    DropReason::RouterLan,
                    ctx.lan.iter().map(Span::net).collect(),
                ),
                (DropReason::RouterOwn, host_spans(&ctx.router)),
                (DropReason::VpnPeer, host_spans(&ctx.exit_peers)),
                (DropReason::Resolver, host_spans(&ctx.resolvers)),
            ],
            private: if ctx.internal {
                Vec::new()
            } else {
                private_nets()
            },
            reserved: reserved_nets(),
            allowed: ctx.reserved_allowed.iter().map(Span::net).collect(),
            widest_v4: ctx.widest_v4,
            widest_v6: ctx.widest_v6,
        }
    }

    /// Why `span` must not be written to the router, if it must not.
    /// A value is refused when it touches any forbidden range, not only when it
    /// lies inside one, so a wide net or a range cannot smuggle an address in.
    fn verdict(&self, span: Span) -> Option<DropReason> {
        let hit = |forbidden: &[Span]| forbidden.iter().any(|f| f.intersects(&span));
        let everything = if span.v4 {
            u128::from(u32::MAX)
        } else {
            u128::MAX
        };
        if span.low == 0 && span.high == everything {
            return Some(DropReason::Unroutable);
        }
        for (reason, forbidden) in self.special.iter().chain(&self.by_owner) {
            if hit(forbidden) {
                return Some(*reason);
            }
        }
        if hit(&self.private) {
            return Some(DropReason::Private);
        }
        if hit(&self.reserved) && !self.allowed.iter().any(|a| span.within(a)) {
            return Some(DropReason::Reserved);
        }
        let widest = if span.v4 {
            self.widest_v4
        } else {
            self.widest_v6
        };
        span.wider_than(widest).then_some(DropReason::TooWide)
    }
}

/// Splits candidates into those safe to write and those dropped with a reason.
pub fn guard(candidates: Vec<Candidate>, ctx: &GuardContext) -> (Vec<Candidate>, Vec<Dropped>) {
    let forbidden = Forbidden::of(ctx);
    let mut kept = Vec::new();
    let mut dropped = Vec::new();
    for candidate in candidates {
        // A range across families is malformed; treat it as unroutable.
        let reason = match Span::of(&candidate.value) {
            Some(span) => forbidden.verdict(span),
            None => Some(DropReason::Unroutable),
        };
        match reason {
            Some(reason) => dropped.push(Dropped {
                value: candidate.value.to_string(),
                origin: candidate.origin,
                reason,
            }),
            None => kept.push(candidate),
        }
    }
    (kept, dropped)
}

/// Whether a set of `next` addresses differs from `previous` too sharply to apply on its own.
/// The first version (`previous == 0`) has nothing to compare with.
pub fn sharp_change(previous: usize, next: usize, shrink: f64, grow: f64) -> bool {
    if previous == 0 {
        return false;
    }
    let (previous, next) = (previous as f64, next as f64);
    next < previous * shrink || next > previous * grow
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(text: &str) -> AddressValue {
        AddressValue::parse(text).unwrap()
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn candidate(text: &str) -> Candidate {
        Candidate {
            value: net(text),
            origin: Origin::Domain("example.test".into()),
        }
    }

    fn ctx() -> GuardContext {
        GuardContext {
            lan: vec![IpNet::new(ip("192.168.1.0"), 24).unwrap()],
            router: vec![ip("11.1.1.1")],
            exit_peers: vec![ip("11.2.2.2")],
            resolvers: vec![ip("11.3.3.3")],
            widest_v4: 8,
            widest_v6: 32,
            internal: false,
            reserved_allowed: Vec::new(),
        }
    }

    fn reason_of(text: &str, ctx: &GuardContext) -> Option<DropReason> {
        let (kept, dropped) = guard(vec![candidate(text)], ctx);
        match (kept.len(), dropped.as_slice()) {
            (1, []) => None,
            (0, [one]) => Some(one.reason),
            other => panic!("unexpected result {other:?}"),
        }
    }

    #[test]
    fn drops_each_forbidden_class() {
        let ctx = ctx();
        let cases = [
            ("0.1.2.3", DropReason::Unroutable),
            ("255.255.255.255", DropReason::Unroutable),
            ("::", DropReason::Unroutable),
            ("0.0.0.0/0", DropReason::Unroutable),
            ("::/0", DropReason::Unroutable),
            ("127.0.0.1", DropReason::Loopback),
            ("::1", DropReason::Loopback),
            ("224.0.0.1", DropReason::Multicast),
            ("ff02::1", DropReason::Multicast),
            ("169.254.1.1", DropReason::LinkLocal),
            ("fe80::1", DropReason::LinkLocal),
            ("192.0.2.1", DropReason::Reserved),
            ("240.0.0.1", DropReason::Reserved),
            ("2001:db8::1", DropReason::Reserved),
            ("10.1.2.3", DropReason::Private),
            ("100.64.0.1", DropReason::Private),
            ("fd00::1", DropReason::Private),
            ("192.168.1.77", DropReason::RouterLan),
            ("11.1.1.1", DropReason::RouterOwn),
            ("11.2.2.2", DropReason::VpnPeer),
            ("11.3.3.3", DropReason::Resolver),
            ("12.0.0.0/7", DropReason::TooWide),
        ];
        for (text, reason) in cases {
            assert_eq!(reason_of(text, &ctx), Some(reason), "{text}");
        }
        assert_eq!(reason_of("11.9.9.9", &ctx), None);
        assert_eq!(reason_of("2a00::1", &ctx), None);
    }

    #[test]
    fn dropped_carries_value_and_origin() {
        let (kept, dropped) = guard(vec![candidate("127.0.0.1"), candidate("11.9.9.9")], &ctx());
        assert_eq!(kept, vec![candidate("11.9.9.9")]);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].value, "127.0.0.1/32");
        assert_eq!(dropped[0].origin, Origin::Domain("example.test".into()));
    }

    #[test]
    fn private_kept_only_for_internal() {
        let mut ctx = ctx();
        assert_eq!(reason_of("10.1.2.3", &ctx), Some(DropReason::Private));
        ctx.internal = true;
        assert_eq!(reason_of("10.1.2.3", &ctx), None);
        // Internal never excuses the router's own LAN.
        assert_eq!(reason_of("192.168.1.5", &ctx), Some(DropReason::RouterLan));
    }

    #[test]
    fn range_overlapping_lan_is_dropped() {
        let ctx = ctx();
        assert_eq!(
            reason_of("192.168.0.200-192.168.1.10", &ctx),
            Some(DropReason::RouterLan)
        );
        assert_eq!(reason_of("11.5.0.1-11.5.0.9", &ctx), None);
        assert_eq!(
            reason_of("11.1.0.1-11.1.1.9", &ctx),
            Some(DropReason::RouterOwn)
        );
    }

    #[test]
    fn widest_threshold_applies_per_family() {
        let ctx = ctx();
        assert_eq!(reason_of("12.0.0.0/7", &ctx), Some(DropReason::TooWide));
        assert_eq!(reason_of("12.0.0.0/8", &ctx), None);
        assert_eq!(reason_of("2a00::/31", &ctx), Some(DropReason::TooWide));
        assert_eq!(reason_of("2a00::/32", &ctx), None);
    }

    #[test]
    fn reserved_allowed_lets_test_ranges_through() {
        let mut ctx = ctx();
        ctx.reserved_allowed = vec![IpNet::new(ip("192.0.2.0"), 24).unwrap()];
        assert_eq!(reason_of("192.0.2.9", &ctx), None);
        assert_eq!(reason_of("198.51.100.9", &ctx), Some(DropReason::Reserved));
    }

    #[test]
    fn sharp_change_thresholds() {
        assert!(sharp_change(100, 49, 0.5, 3.0));
        assert!(!sharp_change(100, 50, 0.5, 3.0));
        assert!(sharp_change(10, 31, 0.5, 3.0));
        assert!(!sharp_change(10, 30, 0.5, 3.0));
        assert!(!sharp_change(0, 5, 0.5, 3.0));
    }
}
