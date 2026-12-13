//! Routing domain model: pure types and validation, no dependency on the rest of the crate.

mod address;
mod guard;
mod source;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    net::IpAddr,
};

use serde::{Deserialize, Serialize};

pub use address::{AddressValue, IpNet, PortSpec, Ports, overlapping_pairs, shared};
pub use guard::{Candidate, GuardContext, guard, sharp_change};
pub use source::{
    DomainMoved, DropReason, Dropped, NewResolution, RefreshSettings, RefreshStatus, Resolution,
    ResolutionId, ResolutionStatus,
};

/// Unix seconds.
pub type Timestamp = i64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelError(String);

impl ModelError {
    pub fn new(message: impl Into<String>) -> ModelError {
        ModelError(message.into())
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ModelError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GroupId(pub i64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DestinationId(pub i64);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NetworkId(pub String);
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ExitId(pub String);
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RuleId(pub String);

/// MAC address, lowercase `aa:bb:cc:dd:ee:ff`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Mac(String);

impl Mac {
    pub fn parse(text: &str) -> Result<Mac, ModelError> {
        let text = text.trim().to_ascii_lowercase();
        let parts: Vec<_> = text.split(':').collect();
        let valid = parts.len() == 6
            && parts
                .iter()
                .all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()));
        if valid {
            Ok(Mac(text))
        } else {
            Err(ModelError::new("invalid MAC address"))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Mac {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Members {
    All,
    Some {
        networks: BTreeSet<NetworkId>,
        devices: BTreeSet<Mac>,
    },
}

impl Members {
    /// Validating constructor: an empty selection is rejected.
    pub fn some(
        networks: impl IntoIterator<Item = NetworkId>,
        devices: impl IntoIterator<Item = Mac>,
    ) -> Result<Members, ModelError> {
        let networks: BTreeSet<_> = networks.into_iter().collect();
        let devices: BTreeSet<_> = devices.into_iter().collect();
        if networks.is_empty() && devices.is_empty() {
            return Err(ModelError::new(
                "group needs at least one network or device",
            ));
        }
        Ok(Members::Some { networks, devices })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub members: Members,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DestinationKind {
    Domains,
    RouterDomains,
    Addresses,
    List,
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    pub id: DestinationId,
    pub name: String,
    pub kind: DestinationKind,
    pub domains: Vec<String>,
    pub list_url: Option<String>,
    pub ports: Ports,
    pub resolvers: Vec<IpAddr>,
    pub internal: bool,
    /// `Some(summary)`: a router rule shown but not edited by UniFork.
    pub read_only: Option<String>,
    #[serde(default)]
    pub groups: BTreeSet<GroupId>,
    #[serde(default)]
    pub exits: Vec<ExitId>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub kill_switch: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    Manual,
    Imported,
    Domain(String),
    /// From a downloaded list; `domain` is set when the address came from resolving a list domain.
    List {
        domain: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddressEntry {
    pub value: AddressValue,
    pub origin: Origin,
    pub comment: String,
    pub first_seen: Timestamp,
    pub last_confirmed: Timestamp,
    /// The list domain this address is watched through, if any.
    pub watch_domain: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// The public address an exit was last seen leaving from, as the check
/// service reported it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitIpInfo {
    pub ip: IpAddr,
    pub country: Option<String>,
    pub country_iso: Option<String>,
    pub city: Option<String>,
    pub asn_org: Option<String>,
    pub checked_at: Timestamp,
}

/// One journal entry. `params` feed the UI translation chosen by `kind`; `text` is the
/// Russian fallback shown in logs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: i64,
    pub at: Timestamp,
    pub level: Level,
    pub kind: String,
    pub object: String,
    pub params: BTreeMap<String, String>,
    pub text: String,
}

/// Trims, then requires 1..=100 characters without control characters.
pub fn validate_name(text: &str) -> Result<String, ModelError> {
    let name = text.trim();
    let length = name.chars().count();
    if length == 0 || length > 100 {
        return Err(ModelError::new("name must be 1 to 100 characters"));
    }
    if name.chars().any(char::is_control) {
        return Err(ModelError::new("name must not contain control characters"));
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_some_rejects_empty() {
        assert!(Members::some([], []).is_err());
    }

    #[test]
    fn members_some_accepts_either_kind() {
        assert!(Members::some([NetworkId("n1".into())], []).is_ok());
        assert!(Members::some([], [Mac::parse("02:00:00:aa:bb:01").unwrap()]).is_ok());
    }

    #[test]
    fn mac_is_normalized() {
        assert_eq!(
            Mac::parse("02:00:00:AA:BB:01").unwrap().as_str(),
            "02:00:00:aa:bb:01"
        );
        assert!(Mac::parse("02:00:00:aa:bb").is_err());
        assert!(Mac::parse("02:00:00:aa:bb:zz").is_err());
    }

    #[test]
    fn name_validation() {
        assert!(validate_name("  ").is_err());
        assert_eq!(validate_name(" Дом ").unwrap(), "Дом");
        assert!(validate_name("a\nb").is_err());
        assert!(validate_name(&"x".repeat(101)).is_err());
        assert!(validate_name(&"x".repeat(100)).is_ok());
    }
}
