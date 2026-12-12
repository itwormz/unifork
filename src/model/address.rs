use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
