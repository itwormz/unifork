//! Router driver contract: what the core needs from a router, independent of vendor.

#[cfg(any(test, feature = "fake-driver"))]
pub mod fake;
pub mod unifi;

use std::{fmt, future::Future, net::IpAddr};

use serde::{Deserialize, Serialize};

use crate::model::{AddressValue, ExitId, Mac, Members, NetworkId, Ports, RuleId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RuleOrder {
    Undocumented,
    Explicit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub kill_switch: bool,
    pub router_domains: bool,
    pub rule_order: RuleOrder,
    pub max_addresses: usize,
}

/// What the UI may show about the router connection. Never a secret value:
/// only the way of signing in and whether the certificate is pinned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouterInfo {
    pub kind: String,
    /// `scheme://host[:port]`, without userinfo, path or query.
    pub controller: String,
    pub site: String,
    /// `token` or `login`.
    pub auth: &'static str,
    pub ca_pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouterNetwork {
    pub id: NetworkId,
    pub name: String,
    pub subnet: Option<String>,
    pub vlan: Option<u16>,
    pub dhcp_dns: Vec<IpAddr>,
    pub local: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouterClient {
    pub mac: Mac,
    pub name: Option<String>,
    pub ip: Option<IpAddr>,
    pub network: Option<NetworkId>,
    pub wired: bool,
    pub online: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExitKind {
    Wan,
    WireGuard,
    OpenVpn,
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExitStatus {
    Connected,
    Connecting,
    Disconnected,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouterExit {
    pub id: ExitId,
    pub name: String,
    pub kind: ExitKind,
    pub enabled: bool,
    pub status: ExitStatus,
    /// WAN addresses of the router on this exit; empty for VPN exits and when unknown.
    pub addresses: Vec<IpAddr>,
    /// VPN server address or hostname; `None` for WAN exits and when unknown.
    pub peer: Option<String>,
    /// Address of the VPN server the tunnel is up with; `None` for WAN exits
    /// and when unknown.
    pub server: Option<IpAddr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum RuleTarget {
    Everything,
    Addresses {
        values: Vec<AddressValue>,
        ports: Ports,
    },
    RouterDomains {
        domains: Vec<String>,
        ports: Ports,
    },
    Unsupported {
        summary: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouterRule {
    pub id: Option<RuleId>,
    pub name: String,
    pub enabled: bool,
    pub kill_switch: bool,
    pub sources: Members,
    pub target: RuleTarget,
    pub exit: ExitId,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouterState {
    pub networks: Vec<RouterNetwork>,
    pub clients: Vec<RouterClient>,
    pub exits: Vec<RouterExit>,
    pub rules: Vec<RouterRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverError {
    Unavailable(String),
    Rejected(String),
    Conflict,
    Unverified(String),
    Unsupported(String),
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DriverError::Unavailable(m) => write!(f, "router unavailable: {m}"),
            DriverError::Rejected(m) => write!(f, "router rejected the change: {m}"),
            DriverError::Conflict => f.write_str("rule was changed on the router meanwhile"),
            DriverError::Unverified(m) => write!(f, "change not confirmed by read-back: {m}"),
            DriverError::Unsupported(m) => write!(f, "unsupported by this router: {m}"),
        }
    }
}

impl std::error::Error for DriverError {}

impl DriverError {
    /// The router says the change was not made: refused, raced or not
    /// writable. Any other error may hide a change that went through.
    pub fn left_router_unchanged(&self) -> bool {
        matches!(
            self,
            DriverError::Rejected(_) | DriverError::Conflict | DriverError::Unsupported(_)
        )
    }
}

/// A VPN client profile to create on the router. The configuration and the
/// credentials pass through: `Debug` shows only the kind and the name.
pub enum NewVpn {
    WireGuard {
        name: String,
        config: String,
    },
    OpenVpn {
        name: String,
        config: String,
        user: String,
        password: String,
    },
}

impl fmt::Debug for NewVpn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, name) = match self {
            NewVpn::WireGuard { name, .. } => ("WireGuard", name),
            NewVpn::OpenVpn { name, .. } => ("OpenVpn", name),
        };
        f.debug_struct(kind)
            .field("name", name)
            .finish_non_exhaustive()
    }
}

/// Every write operation reads back after writing and returns
/// `DriverError::Unverified` when the router state does not match.
pub trait RouterDriver: Send + Sync + 'static {
    fn capabilities(&self) -> Capabilities;
    fn info(&self) -> RouterInfo;
    /// A controller version already known to the driver.
    fn controller_version(&self) -> Option<String> {
        None
    }
    /// Host and port the router is reached at, so the core can learn which
    /// local address leads to it; never a secret.
    fn router_endpoint(&self) -> (String, u16);
    fn read_state(&self) -> impl Future<Output = Result<RouterState, DriverError>> + Send;
    fn create_rule(
        &self,
        rule: &RouterRule,
    ) -> impl Future<Output = Result<RuleId, DriverError>> + Send;
    fn update_rule(
        &self,
        id: &RuleId,
        rule: &RouterRule,
        expected_revision: &str,
    ) -> impl Future<Output = Result<(), DriverError>> + Send;
    fn delete_rule(
        &self,
        id: &RuleId,
        expected_revision: &str,
    ) -> impl Future<Output = Result<(), DriverError>> + Send;
    fn set_exit_enabled(
        &self,
        id: &ExitId,
        enabled: bool,
    ) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// Creates an enabled VPN client profile. Errors never carry the
    /// configuration or the credentials.
    fn create_vpn(&self, vpn: &NewVpn) -> impl Future<Output = Result<(), DriverError>> + Send;
    /// Deletes a VPN client profile; any other exit is `Unsupported`.
    fn delete_vpn(&self, id: &ExitId) -> impl Future<Output = Result<(), DriverError>> + Send;
}
