pub mod rules;
mod state;
mod tls_trust;
mod vpn;

pub use rules::{check_editable, patch_rule};
pub use state::state_from_responses;
pub use tls_trust::Fingerprint;

use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};

use reqwest::{
    Client, Url,
    header::{HeaderMap, HeaderValue},
    redirect::Policy,
};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::OnceCell;

use super::{
    Capabilities, DriverError, NewVpn, RouterDriver, RouterInfo, RouterRule, RouterState, RuleOrder,
};
use crate::model::{ExitId, RuleId};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone)]
pub struct Config {
    url: Url,
    site: String,
    token: HeaderValue,
}

impl Config {
    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn new(url: &str, site: &str, token: &str) -> Result<Self, Error> {
        let url = Url::parse(url).map_err(|_| "invalid UNIFORK_CONTROLLER_URL")?;
        if url.scheme() != "https"
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("UNIFORK_CONTROLLER_URL must be an HTTPS origin".into());
        }
        if site.is_empty()
            || !site
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err("UNIFORK_SITE must be a UniFi internal site name".into());
        }
        if token.trim().is_empty() {
            return Err("UNIFORK_CONTROLLER_API_KEY is empty".into());
        }
        let mut token =
            HeaderValue::from_str(token).map_err(|_| "invalid UNIFORK_CONTROLLER_API_KEY")?;
        token.set_sensitive(true);
        Ok(Self {
            url,
            site: site.to_owned(),
            token,
        })
    }

    pub fn from_env() -> Result<Self, Error> {
        let url = renamed_var("UNIFORK_CONTROLLER_URL", "UNIFORK_URL")
            .ok_or("UNIFORK_CONTROLLER_URL is required")?;
        // A gateway that was never given a second site calls its site `default`.
        let site = std::env::var("UNIFORK_SITE").unwrap_or_else(|_| "default".into());
        let token = renamed_var("UNIFORK_CONTROLLER_API_KEY", "UNIFORK_TOKEN")
            .ok_or("UNIFORK_CONTROLLER_API_KEY is required")?;
        Self::new(&url, &site, &token)
    }
}

/// A variable by its name, or by the name it had up to 0.0.2, with a warning.
pub fn renamed_var(name: &str, old: &str) -> Option<String> {
    renamed(name, old, |key| std::env::var(key).ok())
}

/// As [`renamed_var`], for a file path: kept as the system gives it, even
/// when it is not Unicode.
pub fn renamed_path(name: &str, old: &str) -> Option<PathBuf> {
    renamed(name, old, |key| std::env::var_os(key)).map(PathBuf::from)
}

fn renamed<T>(name: &str, old: &str, var: impl Fn(&str) -> Option<T>) -> Option<T> {
    var(name).or_else(|| {
        let value = var(old)?;
        eprintln!("{old} is renamed to {name}; the old name will stop working in a later release");
        Some(value)
    })
}

/// An error and its causes on one line. reqwest's own message stops at
/// "error sending request", while the TLS reason sits further down.
fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Collection<T> {
    Items(Vec<T>),
    Wrapped { data: Vec<T> },
    Connections { connections: Vec<T> },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplicationInfo {
    application_version: String,
}

pub struct UniFi {
    client: Client,
    url: Url,
    site: String,
    ca_pinned: bool,
    application_version: OnceCell<String>,
}

impl UniFi {
    /// Checks HTTPS at the controller without sending an API key. An
    /// untrusted certificate ends the handshake and returns its fingerprint.
    pub async fn probe(url: &Url, ca: Option<&[u8]>) -> Result<Option<Fingerprint>, Error> {
        let observed = Arc::new(OnceLock::new());
        let response = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .https_only(true)
            .timeout(Duration::from_secs(5))
            .use_preconfigured_tls(tls_trust::probe_config(ca, observed.clone())?)
            .build()?
            .get(url.join("/proxy/network/integration/v1/info")?)
            .send()
            .await;
        if let Some(fingerprint) = observed.get() {
            return Ok(Some(*fingerprint));
        }
        response?;
        Ok(None)
    }

    pub fn connect(config: Config, ca: Option<&[u8]>) -> Result<Self, Error> {
        Self::connect_with_trust(config, ca, None)
    }

    /// `ca` adds roots to the system ones; `fingerprint` instead pins the
    /// exact leaf certificate, as self-signed gateway certificates need.
    pub fn connect_with_trust(
        config: Config,
        ca: Option<&[u8]>,
        fingerprint: Option<Fingerprint>,
    ) -> Result<Self, Error> {
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", config.token);
        let client = Client::builder()
            .default_headers(headers)
            .no_proxy()
            .redirect(Policy::none())
            .https_only(true)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(12))
            .use_preconfigured_tls(tls_trust::client_config(ca, fingerprint)?)
            .build()?;
        Ok(Self {
            client,
            url: config.url,
            site: config.site,
            ca_pinned: ca.is_some() || fingerprint.is_some(),
            application_version: OnceCell::new(),
        })
    }

    pub(crate) fn routes_path(&self) -> String {
        format!("/proxy/network/v2/api/site/{}/trafficroutes", self.site)
    }

    pub(crate) fn networks_path(&self) -> String {
        format!("/proxy/network/api/s/{}/rest/networkconf", self.site)
    }

    /// Raw JSON entries of a collection; any failure means the router was not reached.
    pub(crate) async fn values(
        &self,
        resource: &str,
        path: &str,
    ) -> Result<Vec<Value>, DriverError> {
        self.collection(resource, path)
            .await
            .map_err(|error| DriverError::Unavailable(error.to_string()))
    }

    async fn fetch_application_version(&self) -> Result<String, reqwest::Error> {
        let response = self
            .client
            .get(
                self.url
                    .join("/proxy/network/integration/v1/info")
                    .expect("static path"),
            )
            .timeout(Duration::from_secs(2))
            .send()
            .await?
            .error_for_status()?;
        Ok(response
            .json::<ApplicationInfo>()
            .await?
            .application_version)
    }

    async fn collection<T: serde::de::DeserializeOwned>(
        &self,
        resource: &str,
        path: &str,
    ) -> Result<Vec<T>, Error> {
        let response = self
            .client
            .get(self.url.join(path)?)
            .send()
            .await
            .map_err(|err| format!("{resource}: {}", describe(&err.without_url())))?;
        if !response.status().is_success() {
            return Err(format!("{resource}: HTTP {}", response.status()).into());
        }
        match response
            .json::<Collection<T>>()
            .await
            .map_err(|_| format!("{resource}: unexpected UniFi response"))?
        {
            Collection::Items(items)
            | Collection::Wrapped { data: items }
            | Collection::Connections { connections: items } => Ok(items),
        }
    }
}

impl RouterDriver for UniFi {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            kill_switch: true,
            router_domains: true,
            rule_order: RuleOrder::Undocumented,
            max_addresses: 2048,
        }
    }

    fn info(&self) -> RouterInfo {
        RouterInfo {
            kind: "UniFi".into(),
            controller: self.url.origin().ascii_serialization(),
            site: self.site.clone(),
            auth: "token",
            ca_pinned: self.ca_pinned,
        }
    }

    fn controller_version(&self) -> Option<String> {
        self.application_version
            .get()
            .filter(|version| !version.trim().is_empty())
            .cloned()
    }

    fn router_endpoint(&self) -> (String, u16) {
        let host = self.url.host_str().unwrap_or_default().to_string();
        (host, self.url.port_or_known_default().unwrap_or(443))
    }

    async fn read_state(&self) -> Result<RouterState, DriverError> {
        let (networks, routes) = (self.networks_path(), self.routes_path());
        let clients = format!("/proxy/network/api/s/{}/stat/sta", self.site);
        let connections = format!("/proxy/network/v2/api/site/{}/vpn/connections", self.site);
        let devices = format!("/proxy/network/api/s/{}/stat/device", self.site);
        let (networks, clients, routes, connections, devices, ()) = tokio::try_join!(
            self.values("network configuration", &networks),
            self.values("client inventory", &clients),
            self.values("PBR", &routes),
            // Telemetry is optional: without it exits are reported as Unknown.
            async {
                Ok::<_, DriverError>(
                    self.values("VPN connections", &connections)
                        .await
                        .unwrap_or_default(),
                )
            },
            // Gateway addresses are optional: without them WAN exits report none.
            async {
                Ok::<_, DriverError>(
                    self.values("device inventory", &devices)
                        .await
                        .unwrap_or_default(),
                )
            },
            // About metadata is optional. Retry failures on a later state read.
            async {
                let _ = self
                    .application_version
                    .get_or_try_init(|| self.fetch_application_version())
                    .await;
                Ok::<_, DriverError>(())
            },
        )?;
        Ok(state_from_responses(
            &networks,
            &clients,
            &routes,
            &connections,
            &devices,
        ))
    }

    async fn create_rule(&self, rule: &RouterRule) -> Result<RuleId, DriverError> {
        self.create_router_rule(rule).await
    }

    async fn update_rule(
        &self,
        id: &RuleId,
        rule: &RouterRule,
        expected_revision: &str,
    ) -> Result<(), DriverError> {
        self.update_router_rule(id, rule, expected_revision).await
    }

    async fn delete_rule(&self, id: &RuleId, expected_revision: &str) -> Result<(), DriverError> {
        self.delete_router_rule(id, expected_revision).await
    }

    async fn set_exit_enabled(&self, id: &ExitId, enabled: bool) -> Result<(), DriverError> {
        self.toggle_exit(id, enabled).await
    }

    async fn create_vpn(&self, vpn: &NewVpn) -> Result<(), DriverError> {
        match vpn {
            NewVpn::WireGuard { name, config } => self.create_wireguard(name, config).await,
            NewVpn::OpenVpn {
                name,
                config,
                user,
                password,
            } => self.create_openvpn(name, config, user, password).await,
        }
    }

    async fn delete_vpn(&self, id: &ExitId) -> Result<(), DriverError> {
        self.remove_vpn(id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renamed_variable_prefers_the_new_name_and_falls_back_to_the_old() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| v.to_string())
            }
        };
        let both = env(&[("NEW", "new"), ("OLD", "old")]);
        assert_eq!(renamed("NEW", "OLD", both).as_deref(), Some("new"));
        assert_eq!(
            renamed("NEW", "OLD", env(&[("OLD", "old")])).as_deref(),
            Some("old")
        );
        assert_eq!(renamed("NEW", "OLD", env(&[])), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_renamed_path_keeps_bytes_that_are_not_unicode() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let path = OsString::from_vec(b"/etc/ca-\xff.pem".to_vec());
        let old = |key: &str| (key == "OLD").then(|| path.clone());
        assert_eq!(renamed("NEW", "OLD", old), Some(path.clone()));
    }

    #[test]
    fn network_application_info_supplies_controller_version() {
        let config = Config::new("https://192.0.2.1/", "default", "TEST-TOKEN").unwrap();
        let driver = UniFi::connect(config, None).unwrap();
        assert_eq!(driver.controller_version(), None);
        let info: ApplicationInfo = serde_json::from_str(include_str!(
            "../../../tests/fixtures/unifi/application-info.json"
        ))
        .unwrap();
        driver
            .application_version
            .set(info.application_version)
            .unwrap();
        assert_eq!(driver.controller_version().as_deref(), Some("9.1.123"));
    }

    #[test]
    fn info_shows_origin_and_never_the_token() {
        let config = Config::new("https://192.0.2.1:8443/", "default", "TEST-TOKEN-0000").unwrap();
        let info = UniFi::connect(config, None).unwrap().info();
        assert_eq!(info.controller, "https://192.0.2.1:8443");
        assert_eq!(info.site, "default");
        assert_eq!(info.auth, "token");
        assert!(!info.ca_pinned);
        assert!(!format!("{info:?}").contains("TEST-TOKEN-0000"));
    }
}
