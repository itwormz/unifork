use std::collections::HashSet;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::Method;
use serde_json::{Value, json};

use super::{Error, UniFi};
use crate::{
    driver::{DriverError, RouterRule, RuleTarget},
    model::{AddressValue, IpNet, Members, PortSpec, Ports, RuleId},
};

pub fn revision(rule: &Value) -> String {
    URL_SAFE_NO_PAD.encode(aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA256,
        rule.to_string().as_bytes(),
    ))
}

fn validate_output(output: &str, networks: &[Value]) -> Result<(), Error> {
    if !networks.iter().any(|entry| {
        entry["_id"] == output && matches!(entry["purpose"].as_str(), Some("wan" | "vpn-client"))
    }) {
        return Err("select an available output".into());
    }
    Ok(())
}

pub(crate) fn supports_destination_edit(rule: &Value) -> bool {
    matches!(
        rule["matching_target"].as_str(),
        Some("IP" | "DOMAIN" | "INTERNET")
    ) && rule["regions"].as_array().is_none_or(Vec::is_empty)
}

fn valid_rule_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 150 && !name.chars().any(char::is_control)
}

fn valid_domain(value: &str) -> bool {
    value.len() <= 253
        && value.contains('.')
        && value.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.as_bytes()[0].is_ascii_alphanumeric()
                && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

fn ip_entry(net: IpNet, ports: Value, port_ranges: Value) -> Value {
    let value = if net.is_host() {
        net.addr().to_string()
    } else {
        net.to_string()
    };
    json!({"ip_or_subnet":value, "ip_version": if net.addr().is_ipv4() {"v4"} else {"v6"}, "ports":ports, "port_ranges":port_ranges})
}

fn range_entry(start: std::net::IpAddr, stop: std::net::IpAddr) -> Value {
    json!({"ip_start":start, "ip_stop":stop, "ip_version": if start.is_ipv4() {"v4"} else {"v6"}})
}

fn domain_entry(domain: &str, ports: Value, port_ranges: Value) -> Value {
    json!({"domain":domain.to_ascii_lowercase(), "ports":ports, "port_ranges":port_ranges})
}

/// Read-back check after a PUT (`Some(expected)`) or a DELETE (`None`).
fn read_back_matches(expected: Option<&Value>, found: Option<&Value>) -> bool {
    match expected {
        None => found.is_none(),
        Some(expected) => found == Some(expected),
    }
}

fn contains_all(rule: &Value, expected: &serde_json::Map<String, Value>) -> bool {
    expected
        .iter()
        .all(|(key, value)| rule.get(key) == Some(value))
}

fn ports_json(ports: &Ports) -> (Value, Value) {
    let (mut singles, mut ranges) = (Vec::new(), Vec::new());
    for spec in ports.specs() {
        match *spec {
            PortSpec::One(port) => singles.push(json!(port)),
            PortSpec::Range(start, stop) => {
                ranges.push(json!({"port_start":start, "port_stop":stop}));
            }
        }
    }
    (json!(singles), json!(ranges))
}

fn target_devices(existing: &Value, members: &Members) -> Vec<Value> {
    let existing = existing.as_array().map_or(&[][..], Vec::as_slice);
    let reuse = |kind: &str, key: &str, id: &str, fallback: Value| {
        existing
            .iter()
            .find(|source| {
                source["type"] == kind
                    && source[key]
                        .as_str()
                        .or_else(|| source["mac"].as_str().filter(|_| key == "client_mac"))
                        .is_some_and(|value| value.eq_ignore_ascii_case(id))
            })
            .cloned()
            .unwrap_or(fallback)
    };
    match members {
        Members::All => vec![
            existing
                .iter()
                .find(|source| source["type"] == "ALL_CLIENTS")
                .cloned()
                .unwrap_or_else(|| json!({"type": "ALL_CLIENTS"})),
        ],
        Members::Some { networks, devices } => networks
            .iter()
            .map(|network| {
                let fallback = json!({"type": "NETWORK", "network_id": network.0});
                reuse("NETWORK", "network_id", &network.0, fallback)
            })
            .chain(devices.iter().map(|mac| {
                let fallback = json!({"type": "CLIENT", "client_mac": mac.as_str()});
                reuse("CLIENT", "client_mac", mac.as_str(), fallback)
            }))
            .collect(),
    }
}

/// Applies the managed fields of `rule` to a fresh router object. Everything
/// else, including fields this code does not know, is carried over untouched.
pub fn patch_rule(fresh: &Value, rule: &RouterRule) -> Value {
    let mut body = if fresh.is_object() {
        fresh.clone()
    } else {
        json!({})
    };
    // A name the router already has stays as it is, blank or spaced: only a
    // new one is written, trimmed.
    if !same_name(fresh, rule) {
        body["description"] = json!(rule.name.trim());
    }
    body["enabled"] = json!(rule.enabled);
    body["kill_switch_enabled"] = json!(rule.kill_switch);
    body["target_devices"] = json!(target_devices(&fresh["target_devices"], &rule.sources));
    if body["network_id"] != rule.exit.0.as_str() {
        body["next_hop"] = json!("");
    }
    body["network_id"] = json!(rule.exit.0);
    let (kind, ips, ranges, domains) = match &rule.target {
        RuleTarget::Everything => ("INTERNET", vec![], vec![], vec![]),
        RuleTarget::Addresses { values, ports } => {
            let (singles, port_ranges) = ports_json(ports);
            let (mut ips, mut ranges) = (Vec::new(), Vec::new());
            let mut seen = HashSet::new();
            for value in values.iter().filter(|value| seen.insert(*value)) {
                match value {
                    AddressValue::Net(net) => {
                        ips.push(ip_entry(*net, singles.clone(), port_ranges.clone()));
                    }
                    AddressValue::Range(start, stop) => ranges.push(range_entry(*start, *stop)),
                }
            }
            ("IP", ips, ranges, vec![])
        }
        RuleTarget::RouterDomains { domains, ports } => {
            let (singles, port_ranges) = ports_json(ports);
            let mut seen = HashSet::new();
            let domains = domains
                .iter()
                .filter(|domain| seen.insert(domain.to_ascii_lowercase()))
                .map(|domain| domain_entry(domain, singles.clone(), port_ranges.clone()))
                .collect();
            ("DOMAIN", vec![], vec![], domains)
        }
        RuleTarget::Unsupported { .. } => return body,
    };
    body["matching_target"] = json!(kind);
    body["ip_addresses"] = json!(ips);
    body["ip_ranges"] = json!(ranges);
    body["domains"] = json!(domains);
    body
}

/// Whether `rule` keeps the name the router object `fresh` has.
fn same_name(fresh: &Value, rule: &RouterRule) -> bool {
    fresh["description"].as_str() == Some(rule.name.as_str())
}

fn rejected(message: &str) -> DriverError {
    DriverError::Rejected(message.to_owned())
}

/// Input checks that need no router access; a failure means nothing was written.
fn check_rule(rule: &RouterRule) -> Result<(), DriverError> {
    if rule.exit.0.is_empty() {
        return Err(rejected("rule has no exit"));
    }
    match &rule.sources {
        Members::All => {}
        Members::Some { networks, devices } => {
            if networks.is_empty() && devices.is_empty() || networks.len() + devices.len() > 100 {
                return Err(rejected("select a valid source group"));
            }
        }
    }
    match &rule.target {
        RuleTarget::Unsupported { summary } => {
            return Err(DriverError::Unsupported(format!(
                "cannot write this rule target: {summary}"
            )));
        }
        RuleTarget::Everything => {}
        RuleTarget::Addresses { values, ports } => {
            if values.is_empty() || values.len() > 2048 {
                return Err(rejected("address list is empty or too long"));
            }
            if !ports.is_all() && values.iter().any(|v| matches!(v, AddressValue::Range(..))) {
                return Err(rejected(
                    "UniFi supports ports on addresses and CIDRs, not address ranges",
                ));
            }
        }
        RuleTarget::RouterDomains { domains, .. } => {
            if domains.is_empty() || domains.len() > 1000 {
                return Err(rejected("domain list is empty or too long"));
            }
            if !domains.iter().all(|domain| valid_domain(domain)) {
                return Err(rejected("invalid destination domain"));
            }
        }
    }
    Ok(())
}

/// A name to write must be valid; one the router object `fresh` already has
/// is not written.
fn check_name(fresh: Option<&Value>, rule: &RouterRule) -> Result<(), DriverError> {
    if fresh.is_some_and(|fresh| same_name(fresh, rule)) || valid_rule_name(rule.name.trim()) {
        return Ok(());
    }
    Err(rejected("invalid rule name"))
}

/// The exit and source networks must exist on the router.
fn check_references(rule: &RouterRule, networks: &[Value]) -> Result<(), DriverError> {
    validate_output(&rule.exit.0, networks).map_err(|error| rejected(&error.to_string()))?;
    if let Members::Some {
        networks: wanted, ..
    } = &rule.sources
    {
        let known = |id: &str| {
            networks.iter().any(|entry| {
                entry["_id"] == id
                    && matches!(
                        entry["purpose"].as_str(),
                        Some("corporate" | "guest" | "vlan-only")
                    )
            })
        };
        if !wanted.iter().all(|network| known(&network.0)) {
            return Err(rejected("source is no longer available"));
        }
    }
    Ok(())
}

fn check_id(id: &RuleId) -> Result<(), DriverError> {
    if id.0.is_empty()
        || !id
            .0
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(rejected("invalid rule ID"));
    }
    Ok(())
}

fn find_fresh<'a>(
    rules: &'a [Value],
    id: &RuleId,
    expected_revision: &str,
) -> Result<&'a Value, DriverError> {
    rules
        .iter()
        .find(|rule| rule["_id"] == id.0.as_str())
        .filter(|rule| revision(rule) == expected_revision)
        .ok_or(DriverError::Conflict)
}

/// Region-filtered and unknown-target rules cannot be rewritten: `regions` is not a managed field.
pub fn check_editable(fresh: &Value) -> Result<(), DriverError> {
    if supports_destination_edit(fresh) {
        Ok(())
    } else {
        Err(DriverError::Unsupported(
            "rule has a region filter or an unsupported target".into(),
        ))
    }
}

fn unverified() -> DriverError {
    DriverError::Unverified("rule result could not be verified; refresh before retrying".into())
}

impl UniFi {
    async fn rules_and_networks(&self) -> Result<(Vec<Value>, Vec<Value>), DriverError> {
        let (routes, networks) = (self.routes_path(), self.networks_path());
        tokio::try_join!(
            self.values("PBR", &routes),
            self.values("network configuration", &networks),
        )
    }

    pub(super) async fn create_router_rule(
        &self,
        rule: &RouterRule,
    ) -> Result<RuleId, DriverError> {
        check_rule(rule)?;
        check_name(None, rule)?;
        let (rules, networks) = self.rules_and_networks().await?;
        let name = rule.name.trim();
        if rules.iter().any(|existing| existing["description"] == name) {
            return Err(rejected("a rule with this name already exists"));
        }
        check_references(rule, &networks)?;
        let body = patch_rule(&json!({"regions": []}), rule);
        let path = self.routes_path();
        let url = self
            .url
            .join(&path)
            .map_err(|error| DriverError::Unavailable(error.to_string()))?;
        let response = self.client.post(url).json(&body).send().await;
        let after = self
            .values("PBR creation read-back", &path)
            .await
            .map_err(|_| unverified())?;
        let candidates: Vec<_> = after
            .iter()
            .filter(|found| found["description"] == name)
            .collect();
        let expected = body.as_object().ok_or_else(unverified)?;
        if let [found] = candidates.as_slice()
            && contains_all(found, expected)
            && let Some(id) = found["_id"].as_str()
        {
            return Ok(RuleId(id.to_owned()));
        }
        match response {
            Ok(response) if !response.status().is_success() && candidates.is_empty() => {
                Err(DriverError::Rejected(format!(
                    "UniFi rejected the new rule (HTTP {})",
                    response.status()
                )))
            }
            _ => Err(unverified()),
        }
    }

    pub(super) async fn update_router_rule(
        &self,
        id: &RuleId,
        rule: &RouterRule,
        expected_revision: &str,
    ) -> Result<(), DriverError> {
        check_id(id)?;
        check_rule(rule)?;
        let (rules, networks) = self.rules_and_networks().await?;
        let fresh = find_fresh(&rules, id, expected_revision)?;
        check_name(Some(fresh), rule)?;
        check_editable(fresh)?;
        check_references(rule, &networks)?;
        let body = patch_rule(fresh, rule);
        self.write_rule(Method::PUT, id, Some(&body), fresh).await
    }

    pub(super) async fn delete_router_rule(
        &self,
        id: &RuleId,
        expected_revision: &str,
    ) -> Result<(), DriverError> {
        check_id(id)?;
        let rules = self.values("PBR", &self.routes_path()).await?;
        let fresh = find_fresh(&rules, id, expected_revision)?;
        self.write_rule(Method::DELETE, id, None, fresh).await
    }

    /// One write, then a read-back. A rejection is reported only when the
    /// router still holds exactly the object that was read before the write.
    async fn write_rule(
        &self,
        method: Method,
        id: &RuleId,
        body: Option<&Value>,
        fresh: &Value,
    ) -> Result<(), DriverError> {
        let collection = self.routes_path();
        let url = self
            .url
            .join(&format!("{collection}/{}", id.0))
            .map_err(|error| DriverError::Unavailable(error.to_string()))?;
        let mut request = self.client.request(method, url);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await;
        let after = self
            .values("PBR read-back", &collection)
            .await
            .map_err(|_| unverified())?;
        let found = after.iter().find(|item| item["_id"] == id.0.as_str());
        if read_back_matches(body, found) {
            return Ok(());
        }
        match response {
            Ok(response) if !response.status().is_success() && found == Some(fresh) => {
                Err(DriverError::Rejected(format!(
                    "UniFi rejected the rule change (HTTP {})",
                    response.status()
                )))
            }
            _ => Err(unverified()),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn an_update_goes_only_to_the_rule_as_it_was_read() {
        let read = json!({"_id": "r1", "description": "Office", "enabled": true});
        let expected = revision(&read);
        let id = RuleId("r1".into());

        assert_eq!(
            revision(&read.clone()),
            expected,
            "the same rule, the same revision"
        );
        assert!(find_fresh(std::slice::from_ref(&read), &id, &expected).is_ok());

        let edited = json!({"_id": "r1", "description": "Office", "enabled": false});
        let gone = json!({"_id": "r2", "description": "Office", "enabled": true});
        for rules in [[edited], [gone]] {
            assert!(matches!(
                find_fresh(&rules, &id, &expected),
                Err(DriverError::Conflict)
            ));
        }
    }

    #[test]
    fn a_name_the_router_has_is_neither_checked_nor_rewritten() {
        let rule = |name: &str| RouterRule {
            id: Some(RuleId("r1".into())),
            name: name.into(),
            enabled: true,
            kill_switch: false,
            sources: Members::All,
            target: RuleTarget::Everything,
            exit: crate::model::ExitId("wan".into()),
            revision: String::new(),
        };
        for name in ["", "Office "] {
            let fresh = json!({"_id": "r1", "description": name});
            assert!(check_name(Some(&fresh), &rule(name)).is_ok(), "{name:?}");
            assert_eq!(patch_rule(&fresh, &rule(name))["description"], name);
        }
        let fresh = json!({"_id": "r1", "description": "Office"});
        assert!(
            check_name(Some(&fresh), &rule("")).is_err(),
            "a new blank name"
        );
        assert!(
            check_name(None, &rule("")).is_err(),
            "a new rule's blank name"
        );
        assert_eq!(patch_rule(&fresh, &rule("Home "))["description"], "Home");
    }
}
