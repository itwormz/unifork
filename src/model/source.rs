//! Stored records of dynamic destinations: address versions, drops, refresh status, settings.

use std::{fmt, net::IpAddr};

use serde::{Deserialize, Serialize};

use super::{AddressEntry, AddressValue, DestinationId, Origin, Timestamp};

/// Why an address was kept out of a destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DropReason {
    Unroutable,
    Loopback,
    Multicast,
    LinkLocal,
    Reserved,
    Private,
    RouterLan,
    RouterOwn,
    VpnPeer,
    Resolver,
    TooWide,
    /// A list line that is neither an address nor a domain; the guard never yields it.
    Unparsable,
}

impl fmt::Display for DropReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DropReason::Unroutable => "немаршрутизируемый адрес",
            DropReason::Loopback => "петлевой адрес",
            DropReason::Multicast => "многоадресный адрес",
            DropReason::LinkLocal => "локальный адрес канала",
            DropReason::Reserved => "зарезервированный диапазон",
            DropReason::Private => "частный адрес",
            DropReason::RouterLan => "локальная сеть роутера",
            DropReason::RouterOwn => "собственный адрес роутера",
            DropReason::VpnPeer => "адрес VPN-сервера выхода",
            DropReason::Resolver => "адрес DNS-резолвера",
            DropReason::TooWide => "подсеть шире допустимого",
            DropReason::Unparsable => "не адрес и не домен",
        })
    }
}

/// An address or list line that was dropped, with where it came from and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dropped {
    pub value: String,
    pub origin: Origin,
    pub reason: DropReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ResolutionId(pub i64);

/// Where a stored address version stands relative to the router.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionStatus {
    /// The newest accepted version for its source config.
    Current,
    /// Kept back, with the reason, until someone accepts or rejects it.
    Held(String),
    Previous,
}

/// One stored version of the addresses a destination yielded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub id: ResolutionId,
    pub destination: DestinationId,
    pub config_hash: String,
    pub created_at: Timestamp,
    pub status: ResolutionStatus,
    pub entries: Vec<AddressEntry>,
    pub dropped: Vec<Dropped>,
}

/// A [`Resolution`] before the store assigns its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewResolution {
    pub destination: DestinationId,
    pub config_hash: String,
    pub created_at: Timestamp,
    pub status: ResolutionStatus,
    pub entries: Vec<AddressEntry>,
    pub dropped: Vec<Dropped>,
}

/// A watched address whose domain now resolves elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainMoved {
    pub value: AddressValue,
    pub domain: String,
    pub now: Vec<IpAddr>,
}

/// Outcome of the latest refresh of a dynamic destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshStatus {
    pub config_hash: String,
    pub last_attempt: Timestamp,
    pub last_success: Option<Timestamp>,
    pub last_error: Option<String>,
    pub next_due: Timestamp,
    pub domain_moved: Vec<DomainMoved>,
}

/// Timing, thresholds and retention of dynamic destination refresh; settings key `refresh`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RefreshSettings {
    /// Second choice of resolvers, after the destination's own; empty means DHCP DNS.
    pub resolvers: Vec<IpAddr>,
    /// Bounds of the domain refresh interval, in seconds; the TTL picks within them.
    pub ttl_min: u32,
    pub ttl_max: u32,
    pub list_minutes: u32,
    /// Intervals without a successful refresh after which addresses are stale.
    pub stale_after: u32,
    /// A new set smaller than `shrink` times the previous one is held.
    pub shrink: f64,
    /// A new set larger than `grow` times the previous one is held.
    pub grow: f64,
    pub widest_v4: u8,
    pub widest_v6: u8,
    pub keep_days: u32,
    pub keep_count: usize,
}

impl Default for RefreshSettings {
    fn default() -> RefreshSettings {
        RefreshSettings {
            resolvers: Vec::new(),
            ttl_min: 300,
            ttl_max: 3600,
            list_minutes: 60,
            stale_after: 3,
            shrink: 0.5,
            grow: 3.0,
            widest_v4: 8,
            widest_v6: 32,
            keep_days: 30,
            keep_count: 20,
        }
    }
}
