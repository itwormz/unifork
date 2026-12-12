use std::net::IpAddr;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Error, UniFi};
use crate::{driver::DriverError, model::ExitId};

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "_id")]
    id: String,
    name: String,
    vpn_type: Option<String>,
    #[serde(default)]
    enabled: bool,
}

impl UniFi {
    pub async fn create_wireguard(&self, name: &str, config: &str) -> Result<(), DriverError> {
        let body = wireguard_body(name, config)?;
        self.create_profile(name, WIREGUARD, body).await
    }

    pub async fn create_openvpn(
        &self,
        name: &str,
        config: &str,
        user: &str,
        password: &str,
    ) -> Result<(), DriverError> {
        let body = openvpn_body(name, config, user, password)?;
        self.create_profile(name, OPENVPN, body).await
    }

    pub(super) async fn toggle_exit(&self, id: &ExitId, enabled: bool) -> Result<(), DriverError> {
        let networks = self
            .values("network configuration", &self.networks_path())
            .await?;
        match networks.iter().find(|entry| entry["_id"] == id.0.as_str()) {
            Some(entry) if entry["purpose"] == "wan" => {
                Err(DriverError::Unsupported("WAN cannot be toggled".into()))
            }
            _ => self.toggle_vpn(&id.0, enabled).await,
        }
    }

    async fn toggle_vpn(&self, id: &str, enabled: bool) -> Result<(), DriverError> {
        let rejected = |message: &str| DriverError::Rejected(message.to_owned());
        if !valid_profile_id(id) {
            return Err(rejected("invalid VPN profile ID"));
        }
        let path = self.networks_path();
        let before: Vec<Profile> = self
            .collection("VPN profiles", &path)
            .await
            .map_err(|error| DriverError::Unavailable(error.to_string()))?;
        let profile = before
            .iter()
            .find(|row| {
                row.id == id && matches!(row.vpn_type.as_deref(), Some(WIREGUARD | OPENVPN))
            })
            .ok_or_else(|| rejected("VPN profile not found"))?;
        if profile.enabled == enabled {
            return Ok(());
        }
        let url = self
            .url
            .join(&format!("{path}/{id}"))
            .map_err(|error| DriverError::Unavailable(error.to_string()))?;
        let response = self
            .client
            .put(url)
            .json(&json!({"enabled": enabled}))
            .send()
            .await;
        let unverified = || {
            DriverError::Unverified(
                "VPN state could not be verified; reload before retrying".into(),
            )
        };
        let after: Vec<Profile> = self
            .collection("VPN read-back", &path)
            .await
            .map_err(|_| unverified())?;
        if after
            .iter()
            .any(|row| row.id == id && row.enabled == enabled)
        {
            return Ok(());
        }
        let unchanged = after
            .iter()
            .any(|row| row.id == id && row.enabled == profile.enabled);
        match response {
            Ok(response) if !response.status().is_success() && unchanged => {
                Err(DriverError::Rejected(format!(
                    "UniFi rejected the profile change (HTTP {})",
                    response.status()
                )))
            }
            _ => Err(unverified()),
        }
    }

    /// Posts a new profile and reads it back; a lost reply after UniFi took
    /// the profile is `Unverified`.
    async fn create_profile(&self, name: &str, kind: &str, body: Value) -> Result<(), DriverError> {
        let path = self.networks_path();
        let unavailable = |error: Error| DriverError::Unavailable(error.to_string());
        let before: Vec<Profile> = self
            .collection("VPN profiles", &path)
            .await
            .map_err(unavailable)?;
        if before.iter().any(|entry| entry.name == name) {
            return Err(DriverError::Rejected(
                "a profile with this name already exists".into(),
            ));
        }
        let url = self
            .url
            .join(&path)
            .map_err(|error| unavailable(error.into()))?;
        let response = self.client.post(url).json(&body).send().await;
        let unknown = || {
            DriverError::Unverified(
                "VPN result unknown: check the profile in UniFi before trying again".into(),
            )
        };
        let after: Vec<Profile> = self
            .collection("VPN read-back", &path)
            .await
            .map_err(|_| unknown())?;
        let mut matches = after.iter().filter(|entry| {
            entry.name == name
                && entry.vpn_type.as_deref() == Some(kind)
                && entry.enabled
                && !before.iter().any(|previous| previous.id == entry.id)
        });
        if matches.next().is_some() && matches.next().is_none() {
            return Ok(());
        }
        match response {
            Ok(response) if !response.status().is_success() => Err(DriverError::Rejected(format!(
                "UniFi rejected the {kind} profile (HTTP {})",
                response.status()
            ))),
            _ => Err(unknown()),
        }
    }

    /// Deletes a `vpn-client` profile and reads back; a lost reply with the
    /// profile still there is `Unverified`.
    pub(super) async fn remove_vpn(&self, id: &ExitId) -> Result<(), DriverError> {
        if !valid_profile_id(&id.0) {
            return Err(DriverError::Rejected("invalid VPN profile ID".into()));
        }
        let path = self.networks_path();
        let before = self.values("network configuration", &path).await?;
        deletable(&before, &id.0)?;
        let url = self
            .url
            .join(&format!("{path}/{}", id.0))
            .map_err(|error| DriverError::Unavailable(error.to_string()))?;
        let response = self.client.delete(url).send().await;
        let unverified = || {
            DriverError::Unverified(
                "VPN deletion could not be verified; reload before retrying".into(),
            )
        };
        let after = self
            .values("VPN read-back", &path)
            .await
            .map_err(|_| unverified())?;
        if !after.iter().any(|entry| entry["_id"] == id.0.as_str()) {
            return Ok(());
        }
        match response {
            Ok(response) if !response.status().is_success() => Err(DriverError::Rejected(format!(
                "UniFi refused to delete the VPN profile (HTTP {})",
                response.status()
            ))),
            _ => Err(unverified()),
        }
    }
}

const WIREGUARD: &str = "wireguard-client";
const OPENVPN: &str = "openvpn-client";

fn valid_profile_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// Only a VPN client profile may be deleted, never a WAN or a LAN.
fn deletable(networks: &[Value], id: &str) -> Result<(), DriverError> {
    let entry = networks
        .iter()
        .find(|entry| entry["_id"] == id)
        .ok_or_else(|| DriverError::Rejected("VPN profile not found".into()))?;
    match entry["purpose"].as_str() {
        Some("vpn-client") => Ok(()),
        Some("wan") => Err(DriverError::Unsupported("WAN cannot be deleted".into())),
        _ => Err(DriverError::Unsupported(
            "only VPN client profiles can be deleted".into(),
        )),
    }
}

/// Input UniFi would not take; the messages are fixed texts, never the input.
fn refused(error: Error) -> DriverError {
    DriverError::Unsupported(error.to_string())
}

fn wireguard_body(name: &str, config: &str) -> Result<Value, DriverError> {
    let config = normalize_wireguard(config).map_err(refused)?;
    profile_body(
        name,
        WIREGUARD,
        json!({
            "wireguard_client_mode": "file",
            "wireguard_client_configuration_file": config,
            "wireguard_client_configuration_filename": "unifork.conf",
        }),
    )
}

fn openvpn_body(
    name: &str,
    config: &str,
    user: &str,
    password: &str,
) -> Result<Value, DriverError> {
    if [user, password].iter().any(|value| {
        value.trim().is_empty() || value.len() > 1024 || value.chars().any(char::is_control)
    }) {
        return Err(DriverError::Unsupported(
            "OpenVPN provider username and password are required".into(),
        ));
    }
    validate_openvpn(config).map_err(refused)?;
    profile_body(
        name,
        OPENVPN,
        json!({
            "openvpn_configuration": config,
            "openvpn_configuration_filename": "unifork.ovpn",
            "openvpn_username": user,
            "x_openvpn_password": password,
        }),
    )
}

fn profile_body(name: &str, kind: &str, mut body: Value) -> Result<Value, DriverError> {
    if name.trim().is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(DriverError::Unsupported("invalid VPN profile name".into()));
    }
    body["name"] = json!(name);
    body["purpose"] = json!("vpn-client");
    body["vpn_type"] = json!(kind);
    body["enabled"] = json!(true);
    Ok(body)
}

fn validate_openvpn(config: &str) -> Result<(), Error> {
    if config.len() > 64 * 1024 {
        return Err("OpenVPN configuration exceeds 64 KiB".into());
    }
    let mut block = None;
    let (mut client, mut remote, mut ca) = (false, false, false);
    for line in config.lines().map(str::trim) {
        if let Some(tag) = block {
            if line == format!("</{tag}>") {
                block = None;
            } else if line.contains(['<', '>']) || line.chars().any(char::is_control) {
                return Err("unexpected content in OpenVPN inline block".into());
            }
            continue;
        }
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(tag) = line
            .strip_prefix('<')
            .and_then(|line| line.strip_suffix('>'))
        {
            if !matches!(
                tag,
                "ca" | "cert" | "key" | "tls-auth" | "tls-crypt" | "tls-crypt-v2"
            ) {
                return Err("unsupported OpenVPN inline block".into());
            }
            block = Some(tag);
            ca |= tag == "ca";
            continue;
        }
        if line.contains(['\\', '<', '>', '"', '\''])
            || line.chars().any(|c| c.is_control() && c != '\t')
        {
            return Err("unsupported quoting or escaping in OpenVPN directive".into());
        }
        let mut words = line.split_whitespace();
        match words.next().unwrap_or_default() {
            "client" => client = words.next().is_none(),
            "dev" if words.next() == Some("tun") && words.next().is_none() => {}
            "auth-user-pass" if words.next().is_none() => {}
            "remote" => {
                let host = words.next().ok_or("missing OpenVPN server address")?;
                if !host
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte))
                    || words
                        .next()
                        .is_some_and(|port| !port.parse::<u16>().is_ok_and(|port| port > 0))
                    || words.next().is_some_and(|proto| {
                        !matches!(
                            proto,
                            "udp" | "udp4" | "udp6" | "tcp" | "tcp-client" | "tcp4" | "tcp6"
                        )
                    })
                    || words.next().is_some()
                {
                    return Err("invalid OpenVPN server address or port".into());
                }
                remote = true;
            }
            "proto"
            | "resolv-retry"
            | "nobind"
            | "persist-key"
            | "persist-tun"
            | "cipher"
            | "data-ciphers"
            | "data-ciphers-fallback"
            | "auth"
            | "tls-client"
            | "remote-cert-tls"
            | "verify-x509-name"
            | "compress"
            | "comp-lzo"
            | "verb"
            | "reneg-sec"
            | "disable-occ"
            | "auth-nocache"
            | "key-direction"
            | "explicit-exit-notify"
            | "tun-mtu"
            | "mssfix"
            | "ping"
            | "ping-restart"
            | "connect-retry"
            | "connect-retry-max"
            | "remote-random"
            | "tls-version-min"
            | "tls-version-max"
            | "tls-cipher"
            | "tls-ciphersuites" => {}
            _ => return Err("unsupported OpenVPN directive".into()),
        }
    }
    if block.is_some() || !client || !remote || !ca {
        return Err("OpenVPN requires client, remote, and a complete inline CA block".into());
    }
    Ok(())
}

fn normalize_wireguard(config: &str) -> Result<String, Error> {
    if config.len() > 32768 {
        return Err("WireGuard configuration exceeds 32 KiB".into());
    }
    let mut group = "";
    let mut seen = std::collections::BTreeSet::new();
    let mut lines = Vec::new();
    for line in config.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if matches!(line, "[Interface]" | "[Peer]") && seen.insert(line) {
            group = line;
            lines.push(line.to_owned());
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .map(|(key, value)| (key.trim(), value.trim()))
            .ok_or("expected a WireGuard field")?;
        if !seen.insert(key) || value.is_empty() || value.chars().any(char::is_control) {
            return Err("duplicate or empty WireGuard field".into());
        }
        let value = match (group, key) {
            ("[Interface]", "Address") | ("[Peer]", "AllowedIPs") => value
                .split(',')
                .map(|address| normalize_cidr(address.trim()))
                .collect::<Result<Vec<_>, _>>()?
                .join(", "),
            ("[Interface]", "PrivateKey") | ("[Peer]", "PublicKey" | "PresharedKey") => {
                if !STANDARD.decode(value).is_ok_and(|bytes| bytes.len() == 32) {
                    return Err("invalid WireGuard key".into());
                }
                value.to_owned()
            }
            ("[Peer]", "Endpoint") => {
                let (host, port) = value.rsplit_once(':').ok_or("invalid WireGuard endpoint")?;
                if host.is_empty()
                    || port.parse::<u16>().ok().filter(|port| *port > 0).is_none()
                    || !host
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte))
                {
                    return Err("invalid WireGuard endpoint".into());
                }
                value.to_owned()
            }
            ("[Interface]", "DNS" | "MTU") | ("[Peer]", "PersistentKeepalive") => value.to_owned(),
            _ => return Err("unsupported WireGuard directive".into()),
        };
        lines.push(format!("{key} = {value}"));
    }
    if [
        "Address",
        "PrivateKey",
        "PublicKey",
        "Endpoint",
        "AllowedIPs",
    ]
    .into_iter()
    .any(|field| !seen.contains(field))
    {
        return Err("missing required WireGuard field".into());
    }
    Ok(lines.join("\n") + "\n")
}

fn normalize_cidr(value: &str) -> Result<String, Error> {
    let (address, prefix) = value.split_once('/').unwrap_or((value, ""));
    let address: IpAddr = address
        .parse()
        .map_err(|_| "invalid WireGuard IP address")?;
    let max = if address.is_ipv4() { 32 } else { 128 };
    let prefix = if prefix.is_empty() {
        max
    } else {
        prefix
            .parse::<u8>()
            .ok()
            .filter(|prefix| *prefix <= max)
            .ok_or("invalid WireGuard IP prefix")?
    };
    Ok(format!("{address}/{prefix}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up keys: 32 zero bytes and 32 bytes of 0x01.
    const WG: &str = "[Interface]\nPrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\nAddress = 10.0.0.2\n[Peer]\nPublicKey = AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\nEndpoint = vpn.example.invalid:51820\nAllowedIPs = 0.0.0.0/0\n";
    const OVPN: &str =
        "client\ndev tun\nremote vpn.example.invalid 1194 udp\n<ca>\nPLACEHOLDER-CA\n</ca>\n";

    fn message(error: DriverError) -> String {
        error.to_string()
    }

    #[test]
    fn wireguard_body_is_a_vpn_client_profile() {
        let body = wireguard_body("Офис", WG).unwrap();
        assert_eq!(body["name"], "Офис");
        assert_eq!(body["purpose"], "vpn-client");
        assert_eq!(body["vpn_type"], "wireguard-client");
        assert_eq!(body["enabled"], true);
        assert_eq!(body["wireguard_client_mode"], "file");
        let file = body["wireguard_client_configuration_file"]
            .as_str()
            .unwrap();
        assert!(file.contains("Address = 10.0.0.2/32"), "{file}");
    }

    #[test]
    fn openvpn_body_carries_the_credentials() {
        let body = openvpn_body("Провайдер", OVPN, "placeholder-user", "placeholder-pass").unwrap();
        assert_eq!(body["purpose"], "vpn-client");
        assert_eq!(body["vpn_type"], "openvpn-client");
        assert_eq!(body["openvpn_username"], "placeholder-user");
        assert_eq!(body["x_openvpn_password"], "placeholder-pass");
        assert_eq!(body["openvpn_configuration"], OVPN);
    }

    #[test]
    fn invalid_input_is_refused_without_echo() {
        let name = "x".repeat(101);
        assert!(matches!(
            wireguard_body(&name, WG),
            Err(DriverError::Unsupported(_))
        ));
        // 100 Cyrillic letters are 200 bytes but still a valid name.
        assert!(wireguard_body(&"ж".repeat(100), WG).is_ok());
        let error = openvpn_body("Провайдер", OVPN, "placeholder-user", " ").unwrap_err();
        assert!(matches!(error, DriverError::Unsupported(_)), "{error}");
        let secret = "placeholder-secret-0451";
        let bad = format!("{OVPN}{secret}\n");
        let text = message(openvpn_body("Провайдер", &bad, "user", secret).unwrap_err());
        assert!(!text.contains(secret), "{text}");
        let bad = format!("{WG}PrivateKey = {secret}\n");
        let text = message(wireguard_body("Офис", &bad).unwrap_err());
        assert!(!text.contains(secret), "{text}");
    }

    #[test]
    fn only_vpn_client_profiles_are_deletable() {
        let networks = [
            json!({"_id": "wan1", "purpose": "wan"}),
            json!({"_id": "lan1", "purpose": "corporate"}),
            json!({"_id": "vpn1", "purpose": "vpn-client", "vpn_type": "wireguard-client"}),
        ];
        assert_eq!(deletable(&networks, "vpn1"), Ok(()));
        assert!(matches!(
            deletable(&networks, "wan1"),
            Err(DriverError::Unsupported(_))
        ));
        assert!(matches!(
            deletable(&networks, "lan1"),
            Err(DriverError::Unsupported(_))
        ));
        assert!(matches!(
            deletable(&networks, "gone"),
            Err(DriverError::Rejected(_))
        ));
    }
}
