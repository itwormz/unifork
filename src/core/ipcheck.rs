//! Public IP check of a VPN exit (spec §7c): a temporary rule sends this
//! device's requests to the check service through the exit, one request
//! pinned to the service's addresses tells the address it leaves from, and
//! the rule goes away whatever the outcome.

use std::{
    collections::{BTreeSet, HashSet},
    fmt,
    net::IpAddr,
    time::Duration,
};

use tokio::time::{Instant, timeout_at};

use serde::Deserialize;

use super::{
    Service,
    events::{self, kind},
};
use crate::{
    driver::{ExitKind, ExitStatus, RouterDriver, RouterRule, RouterState, RuleTarget},
    fetch::{FetchError, Fetcher, public_address},
    model::{AddressValue, ExitId, ExitIpInfo, IpNet, Level, Members, Ports, Timestamp},
};

/// Name of the temporary rule; rules with this name are never imported and
/// are removed on every tick.
pub const CHECK_RULE: &str = "UniFork check";
/// The router takes a few seconds to put a new rule in force, so the first
/// request waits `CHECK_SETTLE` and an answer from the WAN is asked again.
pub const CHECK_SETTLE: Duration = Duration::from_secs(3);
pub const CHECK_ATTEMPTS: usize = 8;
pub const CHECK_PAUSE: Duration = Duration::from_secs(3);
/// The lookup of the service, the requests and the pauses between them,
/// counted from the start of the check (spec §7c).
const CHECK_BUDGET: Duration = Duration::from_secs(35);
/// How long a removed check rule may still route: an answer with the
/// address the previous check of another exit got is that rule's, not this one's.
const CHECK_RULE_LINGER: Duration = Duration::from_secs(60);
/// Answers with that address in a row after which it is this exit's own:
/// two exits may share an address, and a removed rule stops routing well
/// before the last of them.
const LINGERING_ANSWERS: usize = 4;
const CHECK_HOST: &str = "ifconfig.co";

/// The last check that succeeded, kept by the service.
#[derive(Debug, Clone)]
pub(super) struct LastCheck {
    exit: ExitId,
    ip: IpAddr,
    at: Instant,
}
const CHECK_URL: &str = "https://ifconfig.co/json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpCheckError {
    /// UniFork's device is neither saved nor found among the router's clients.
    NoDevice,
    /// The exit is not a VPN on the router.
    NotVpn,
    /// The answer came from a WAN address: the rule did not take.
    ViaWan,
    /// The check service did not answer through the tunnel.
    Timeout,
    Failed,
}

impl IpCheckError {
    pub fn code(&self) -> &'static str {
        match self {
            IpCheckError::NoDevice => "no_device",
            IpCheckError::NotVpn => "not_vpn",
            IpCheckError::ViaWan => "via_wan",
            IpCheckError::Timeout => "timeout",
            IpCheckError::Failed => "failed",
        }
    }
}

impl fmt::Display for IpCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            IpCheckError::NoDevice => "UniFork was not found among the router's clients",
            IpCheckError::NotVpn => "exit is not a VPN",
            IpCheckError::ViaWan => "the request went around the VPN",
            IpCheckError::Timeout => "no answer through the VPN",
            IpCheckError::Failed => "check failed",
        })
    }
}

impl std::error::Error for IpCheckError {}

/// The fields of the check service's answer that are kept.
#[derive(Deserialize)]
struct Answer {
    ip: IpAddr,
    country: Option<String>,
    country_iso: Option<String>,
    city: Option<String>,
    asn_org: Option<String>,
}

/// What deleting the check rules did.
struct Removal {
    all_gone: bool,
    /// Every deletion that failed was refused, and none went through.
    router_unchanged: bool,
}

fn is_check(rule: &RouterRule) -> bool {
    rule.name == CHECK_RULE
}

impl<D: RouterDriver, F: Fetcher> Service<D, F> {
    /// Checks the public address of a VPN exit (F7) under the write lock and
    /// journals the outcome; a success is saved with the exit. The driver's
    /// and the network's text goes to stderr only.
    pub async fn check_exit_ip(
        &self,
        id: &ExitId,
        now: Timestamp,
    ) -> Result<ExitIpInfo, IpCheckError> {
        let _guard = self.lock_write().await;
        let deadline = Instant::now() + CHECK_BUDGET;
        let state = self.driver.read_state().await;
        let name = state
            .as_ref()
            .ok()
            .and_then(|state| state.exits.iter().find(|e| e.id == *id))
            .map_or_else(|| id.0.clone(), |e| e.name.clone());
        let result = match &state {
            Ok(state) => self.check_locked(id, state, now, deadline).await,
            Err(error) => {
                eprintln!("ip check: exit {}: {error}", id.0);
                Err(IpCheckError::Failed)
            }
        };
        let object = format!("exit:{}", id.0);
        match &result {
            Ok(info) => {
                *self.last_check.lock().unwrap_or_else(|e| e.into_inner()) = Some(LastCheck {
                    exit: id.clone(),
                    ip: info.ip,
                    at: Instant::now(),
                });
                let (exit, saved) = (id.clone(), info.clone());
                let stored = self
                    .store
                    .write(move |repo| repo.set_exit_ip(&exit, &saved))
                    .await;
                if let Err(error) = stored {
                    eprintln!("ip check: exit {}: not saved: {error}", id.0);
                }
                let text = format!("\"{name}\": external IP checked");
                let params = events::params(Some(&name), None);
                self.record(
                    now,
                    Level::Info,
                    kind::EXIT_IP_CHECKED,
                    &object,
                    params,
                    text,
                )
                .await;
            }
            Err(error) => {
                let text = format!("\"{name}\": {error}");
                let params = events::params(Some(&name), Some(error.code()));
                self.record(
                    now,
                    Level::Warn,
                    kind::EXIT_IP_CHECK_FAILED,
                    &object,
                    params,
                    text,
                )
                .await;
            }
        }
        result
    }

    async fn check_locked(
        &self,
        id: &ExitId,
        state: &RouterState,
        now: Timestamp,
        deadline: Instant,
    ) -> Result<ExitIpInfo, IpCheckError> {
        let device = self
            .self_device(state)
            .await
            .ok_or(IpCheckError::NoDevice)?;
        let vpn = state
            .exits
            .iter()
            .any(|e| e.id == *id && e.kind != ExitKind::Wan);
        if !vpn {
            return Err(IpCheckError::NotVpn);
        }
        let hosts = [CHECK_HOST.to_string()];
        let lookup = timeout_at(deadline, self.fetcher.resolve(&hosts, &[]))
            .await
            .map_err(|_| IpCheckError::Timeout)?;
        let ips: Vec<IpAddr> = lookup
            .into_iter()
            .filter_map(|lookup| lookup.result.ok())
            .flat_map(|(ips, _)| ips)
            .filter(|ip| ip.is_ipv4() && public_address(*ip))
            .collect();
        if ips.is_empty() {
            return Err(IpCheckError::Failed);
        }
        let rule = RouterRule {
            id: None,
            name: CHECK_RULE.to_string(),
            enabled: true,
            kill_switch: true,
            sources: Members::Some {
                networks: BTreeSet::new(),
                devices: BTreeSet::from([device]),
            },
            target: RuleTarget::Addresses {
                values: ips
                    .iter()
                    .filter_map(|ip| IpNet::new(*ip, 32).ok().map(AddressValue::Net))
                    .collect(),
                ports: Ports::default(),
            },
            exit: id.clone(),
            revision: String::new(),
        };
        let lingering: Option<IpAddr> = self
            .last_check
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|last| last.exit != *id && last.at.elapsed() < CHECK_RULE_LINGER)
            .map(|last| last.ip);
        let created = self.driver.create_rule(&rule).await;
        let result = match created {
            Ok(_) => {
                let wan: Vec<IpAddr> = state
                    .exits
                    .iter()
                    .filter(|e| e.kind == ExitKind::Wan)
                    .flat_map(|e| e.addresses.iter().copied())
                    .collect();
                self.ask(&ips, &wan, lingering, deadline).await
            }
            Err(error) => {
                eprintln!("ip check: exit {}: rule not created: {error}", id.0);
                Err(IpCheckError::Failed)
            }
        };
        // A create whose reply was lost may still have written the rule.
        self.remove_check_rules_fresh(id, now).await;
        let answer = result?;
        Ok(ExitIpInfo {
            ip: answer.ip,
            country: answer.country,
            country_iso: answer.country_iso,
            city: answer.city,
            asn_org: answer.asn_org,
            checked_at: now,
        })
    }

    /// Asks the check service until `deadline`; out of time is `Timeout`.
    async fn ask(
        &self,
        ips: &[IpAddr],
        wan: &[IpAddr],
        lingering: Option<IpAddr>,
        deadline: Instant,
    ) -> Result<Answer, IpCheckError> {
        timeout_at(deadline, self.ask_attempts(ips, wan, lingering))
            .await
            .unwrap_or(Err(IpCheckError::Timeout))
    }

    /// Asks the check service up to `CHECK_ATTEMPTS` times. Only a passing
    /// outcome is asked again: an answer from a WAN address (the rule is not
    /// in force yet), from the `lingering` address of the previous check's
    /// rule, a timeout or a network error. Anything else is final.
    async fn ask_attempts(
        &self,
        ips: &[IpAddr],
        wan: &[IpAddr],
        lingering: Option<IpAddr>,
    ) -> Result<Answer, IpCheckError> {
        let mut outcome = Err(IpCheckError::Failed);
        let mut lingered = 0;
        for attempt in 0..CHECK_ATTEMPTS {
            let pause = if attempt == 0 {
                CHECK_SETTLE
            } else {
                CHECK_PAUSE
            };
            tokio::time::sleep(pause).await;
            let body = match self.fetcher.fetch_pinned(CHECK_URL, ips).await {
                Ok(body) => body,
                Err(error) => {
                    eprintln!("ip check: request failed: {error}");
                    // A network error is no sign the rule is not in force
                    // (that is a timeout), but it is worth another try.
                    lingered = 0;
                    outcome = match error {
                        FetchError::Timeout => Err(IpCheckError::Timeout),
                        FetchError::Network(_) => Err(IpCheckError::Failed),
                        _ => return Err(IpCheckError::Failed),
                    };
                    continue;
                }
            };
            match serde_json::from_str::<Answer>(&body) {
                Ok(answer) if wan.contains(&answer.ip) => {
                    lingered = 0;
                    eprintln!(
                        "ip check: attempt {}: answered through the WAN",
                        attempt + 1
                    );
                    outcome = Err(IpCheckError::ViaWan);
                }
                Ok(answer) if Some(answer.ip) == lingering && lingered + 1 < LINGERING_ANSWERS => {
                    lingered += 1;
                    eprintln!(
                        "ip check: attempt {}: answered through the previous check's exit",
                        attempt + 1
                    );
                    outcome = Err(IpCheckError::Timeout);
                }
                Ok(answer) => return Ok(answer),
                Err(error) => {
                    eprintln!("ip check: unreadable answer: {error}");
                    return Err(IpCheckError::Failed);
                }
            }
        }
        outcome
    }

    /// Reads the router afresh for the revisions and deletes every check
    /// rule; a rule left behind is journaled and left to the sweep.
    async fn remove_check_rules_fresh(&self, id: &ExitId, now: Timestamp) {
        let removed = match self.driver.read_state().await {
            Ok(state) => self.remove_check_rules(&state).await.all_gone,
            Err(error) => {
                eprintln!("ip check: router not read: {error}");
                false
            }
        };
        if !removed {
            let text =
                "The temporary check rule was not deleted; the cleanup will remove it".to_string();
            self.record(
                now,
                Level::Warn,
                kind::CHECK_RULE_LEFT,
                &format!("exit:{}", id.0),
                events::params(None, None),
                text,
            )
            .await;
        }
    }

    /// Deletes the check rules of `state`.
    async fn remove_check_rules(&self, state: &RouterState) -> Removal {
        let mut removal = Removal {
            all_gone: true,
            router_unchanged: true,
        };
        for rule in state.rules.iter().filter(|r| is_check(r)) {
            let Some(rule_id) = &rule.id else { continue };
            match self.driver.delete_rule(rule_id, &rule.revision).await {
                Ok(()) => removal.router_unchanged = false,
                Err(error) => {
                    eprintln!("ip check: rule {} not deleted: {error}", rule_id.0);
                    removal.all_gone = false;
                    removal.router_unchanged &= error.left_router_unchanged();
                }
            }
        }
        self.refresh();
        removal
    }

    /// Deletes check rules left on the router (F8), under the write lock so a
    /// running check keeps its own.
    pub async fn sweep_checks(&self, state: &RouterState) {
        if !state.rules.iter().any(is_check) {
            return;
        }
        let guard = self.lock_write().await;
        if self.remove_check_rules(state).await.router_unchanged {
            // Every deletion was refused: the look at the router stays valid.
            guard.release_unwritten();
        }
    }

    /// Runs the one check after a VPN import (F9) for exits that are now
    /// connected, once UniFork's device is chosen; one attempt, whatever its
    /// outcome, clears the wait. A wait of an exit the router no longer has
    /// is dropped without a check.
    pub async fn run_pending_checks(&self, now: Timestamp, state: &RouterState) {
        let pending = self.store.read(|repo| repo.ip_checks_pending()).await;
        let pending = pending.unwrap_or_else(|error| {
            eprintln!("ip check: pending not read: {error}");
            Vec::new()
        });
        self.check_pending(now, state, pending).await;
    }

    /// The checks of `pending`, read a moment ago: each exit's flag is read
    /// again right before its check, since `delete_vpn` may have cleared it
    /// meanwhile, and a deleted VPN gets no check and no journal entry.
    async fn check_pending(&self, now: Timestamp, state: &RouterState, pending: Vec<ExitId>) {
        if pending.is_empty() {
            return;
        }
        let device_chosen = self.self_device(state).await.is_some();
        let mut absent = Vec::new();
        for id in pending {
            let Some(exit) = state.exits.iter().find(|e| e.id == id) else {
                absent.push(id);
                continue;
            };
            if exit.status != ExitStatus::Connected || !device_chosen {
                continue;
            }
            if !self.is_pending(&id).await {
                continue;
            }
            // The outcome is journaled by the check itself.
            let _ = self.check_exit_ip(&id, now).await;
            self.clear_pending(&id).await;
        }
        self.drop_pending_of_gone(absent).await;
    }

    /// Drops the waits of exits that `state` lacks, once a fresh read agrees:
    /// `state` may predate a VPN created since, whose wait must stay.
    async fn drop_pending_of_gone(&self, absent: Vec<ExitId>) {
        if absent.is_empty() {
            return;
        }
        let Some(live) = self.exit_ids().await else {
            return;
        };
        for id in absent.iter().filter(|id| !live.contains(id)) {
            self.clear_pending(id).await;
        }
    }

    async fn is_pending(&self, id: &ExitId) -> bool {
        let pending = self.store.read(|repo| repo.ip_checks_pending()).await;
        pending.is_ok_and(|list| list.contains(id))
    }

    async fn clear_pending(&self, id: &ExitId) {
        let exit = id.clone();
        let cleared = self
            .store
            .write(move |repo| repo.set_ip_check_pending(&exit, false))
            .await;
        if let Err(error) = cleared {
            eprintln!("ip check: exit {}: pending not cleared: {error}", id.0);
        }
    }

    /// The ids of the router's exits, from a fresh read; `None` when the
    /// router could not be read.
    pub(super) async fn exit_ids(&self) -> Option<HashSet<ExitId>> {
        match self.driver.read_state().await {
            Ok(state) => Some(state.exits.into_iter().map(|e| e.id).collect()),
            Err(error) => {
                eprintln!("ip check: exits not read: {error}");
                None
            }
        }
    }

    /// Marks a freshly created VPN exit for its one check (F9). The exit is
    /// the one named `name` whose id was not in `known`, the ids from before
    /// the create; with none or several of them nothing is marked.
    pub(super) async fn note_vpn_for_check(&self, name: &str, known: &HashSet<ExitId>) {
        let state = match self.driver.read_state().await {
            Ok(state) => state,
            Err(error) => {
                eprintln!("ip check: new VPN not found: {error}");
                return;
            }
        };
        let mut found = state
            .exits
            .iter()
            .filter(|e| e.name == name && e.kind != ExitKind::Wan && !known.contains(&e.id));
        let (Some(exit), None) = (found.next(), found.next()) else {
            eprintln!("ip check: new VPN not found by its new id");
            return;
        };
        let id = exit.id.clone();
        let marked = self
            .store
            .write(move |repo| repo.set_ip_check_pending(&id, true))
            .await;
        if let Err(error) = marked {
            eprintln!("ip check: new VPN not marked: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use super::*;
    use crate::core::selfdev::{Endpoint, Facts, LocalFacts};
    use crate::{
        driver::{
            DriverError, ExitKind, ExitStatus, NewVpn, RouterClient, RouterExit, RouterRule,
            RouterState, RuleTarget,
            fake::{FakeDriver, FakeOp},
        },
        fetch::{FetchError, fake::FakeFetcher},
        model::{AddressValue, ExitId, Level, Mac, Members, NetworkId, Ports, RuleId, Timestamp},
        store::Store,
    };

    const T0: Timestamp = 1_800_000_000;
    const VPN: &str = "wg-a";
    const WAN: &str = "wan";
    const WAN_IP: &str = "198.51.100.1";
    const ANSWER: &str = r#"{"ip":"203.0.113.9","country":"Netherlands","country_iso":"NL","asn_org":"Example Net"}"#;

    type Core = Service<FakeDriver, FakeFetcher>;

    fn exit(id: &str, kind: ExitKind, addresses: &[&str]) -> RouterExit {
        RouterExit {
            id: ExitId(id.into()),
            name: id.to_uppercase(),
            kind,
            enabled: true,
            status: ExitStatus::Connected,
            addresses: addresses.iter().map(|a| a.parse().unwrap()).collect(),
            peer: None,
            server: None,
        }
    }

    fn rule(id: &str, name: &str) -> RouterRule {
        RouterRule {
            id: Some(RuleId(id.into())),
            name: name.into(),
            enabled: true,
            kill_switch: false,
            sources: Members::some([NetworkId("lan".into())], []).unwrap(),
            target: RuleTarget::Addresses {
                values: vec![AddressValue::parse("192.0.2.1").unwrap()],
                ports: Ports::default(),
            },
            exit: ExitId(VPN.into()),
            revision: String::new(),
        }
    }

    fn service_with(rules: Vec<RouterRule>) -> Core {
        let driver = FakeDriver::new(RouterState {
            networks: Vec::new(),
            clients: Vec::new(),
            exits: vec![
                exit(WAN, ExitKind::Wan, &[WAN_IP]),
                exit(VPN, ExitKind::WireGuard, &[]),
            ],
            rules,
        });
        let fetcher = FakeFetcher::new();
        let resolved = ["8.8.8.8", "2001:db8::1", "8.8.4.4", "10.0.0.1"];
        let resolved = resolved.iter().map(|a| a.parse().unwrap()).collect();
        fetcher.set_lookup("ifconfig.co", Ok((resolved, 60)));
        Service::new(driver, fetcher, Store::open_memory())
    }

    fn service() -> Core {
        service_with(vec![rule("r1", "Работа")])
    }

    fn device() -> Mac {
        Mac::parse("02:00:00:00:00:01").unwrap()
    }

    /// Local facts a test hands to the service.
    struct FixedFacts(Facts);

    impl LocalFacts for FixedFacts {
        fn gather(&self, _router: &Endpoint) -> Facts {
            self.0.clone()
        }
    }

    fn client(mac: &str, ip: &str, online: bool) -> RouterClient {
        RouterClient {
            mac: Mac::parse(mac).unwrap(),
            name: Some("UniFork host".into()),
            ip: Some(ip.parse().unwrap()),
            network: None,
            wired: true,
            online,
        }
    }

    async fn with_device(service: &Core) {
        service
            .store()
            .write(|repo| repo.set_self_device(Some(&device())))
            .await
            .unwrap();
    }

    /// Answers every pinned request with `answer` and counts the requests.
    fn answer(
        service: &Core,
        answer: impl Fn() -> Result<String, FetchError> + Send + Sync + 'static,
    ) -> Arc<AtomicUsize> {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        service.fetcher().on_pinned(move |_, _| {
            counter.fetch_add(1, Ordering::SeqCst);
            answer()
        });
        calls
    }

    fn vpn() -> ExitId {
        ExitId(VPN.into())
    }

    async fn kinds(service: &Core) -> Vec<String> {
        let events = service.events(None, 100).await.unwrap();
        events.into_iter().map(|e| e.kind).collect()
    }

    async fn tick(service: &Core, now: Timestamp) {
        if let Some(state) = service.observe(now).await {
            service.failover(now, &state).await;
            service.sweep_checks(&state).await;
            service.run_pending_checks(now, &state).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ip_check_reports_the_tunnel_address() {
        let service = Arc::new(service());
        with_device(&service).await;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (weak, log) = (Arc::downgrade(&service), seen.clone());
        service.fetcher().on_pinned(move |url, addrs| {
            let rules = weak.upgrade().unwrap().driver().state().rules;
            log.lock()
                .unwrap()
                .push((url.to_string(), addrs.to_vec(), rules));
            Ok(ANSWER.into())
        });

        let info = service.check_exit_ip(&vpn(), T0).await.unwrap();

        assert_eq!(info.ip, "203.0.113.9".parse::<std::net::IpAddr>().unwrap());
        assert_eq!(info.country.as_deref(), Some("Netherlands"));
        assert_eq!(info.country_iso.as_deref(), Some("NL"));
        assert_eq!(info.city, None);
        assert_eq!(info.asn_org.as_deref(), Some("Example Net"));
        assert_eq!(info.checked_at, T0);
        let saved = service.store().read(|repo| repo.exit_ip(&vpn())).await;
        assert_eq!(saved.unwrap(), Some(info));

        let seen = std::mem::take(&mut *seen.lock().unwrap());
        assert_eq!(seen.len(), 1);
        let (url, addrs, rules) = &seen[0];
        assert_eq!(url, "https://ifconfig.co/json");
        let pinned: Vec<std::net::IpAddr> =
            vec!["8.8.8.8".parse().unwrap(), "8.8.4.4".parse().unwrap()];
        assert_eq!(addrs, &pinned);
        let check = rules.iter().find(|r| r.name == CHECK_RULE).unwrap();
        assert!(check.enabled && check.kill_switch);
        assert_eq!(check.sources, Members::some([], [device()]).unwrap());
        assert_eq!(
            check.target,
            RuleTarget::Addresses {
                values: vec![
                    AddressValue::parse("8.8.8.8/32").unwrap(),
                    AddressValue::parse("8.8.4.4/32").unwrap(),
                ],
                ports: Ports::default(),
            }
        );
        assert_eq!(check.exit, vpn());

        let after = service.driver().state().rules;
        assert_eq!(after.len(), 1);
        assert!(after.iter().all(|r| r.name != CHECK_RULE));
        assert!(
            kinds(&service)
                .await
                .contains(&"exit_ip_checked".to_string())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ip_check_always_removes_its_rule() {
        let via_wan = || Ok(format!(r#"{{"ip":"{WAN_IP}"}}"#));
        let timeout = || Err(FetchError::Timeout);
        type Case = (
            Box<dyn Fn() -> Result<String, FetchError> + Send + Sync>,
            bool,
            Result<(), IpCheckError>,
            usize,
        );
        let cases: Vec<Case> = vec![
            (
                Box::new(via_wan),
                false,
                Err(IpCheckError::ViaWan),
                CHECK_ATTEMPTS,
            ),
            (
                Box::new(timeout),
                false,
                Err(IpCheckError::Timeout),
                CHECK_ATTEMPTS,
            ),
            (Box::new(timeout), true, Err(IpCheckError::Failed), 0),
        ];
        for (reply, create_fails, expected, requests) in cases {
            let service = service();
            with_device(&service).await;
            let before = service.driver().state().rules.len();
            if create_fails {
                let refusal = DriverError::Rejected("refused".into());
                service.driver().fail_next(FakeOp::Create, refusal);
            }
            let calls = answer(&service, reply);
            let result = service.check_exit_ip(&vpn(), T0).await.map(|_| ());
            assert_eq!(result, expected);
            assert_eq!(calls.load(Ordering::SeqCst), requests, "{expected:?}");
            assert_eq!(service.driver().state().rules.len(), before, "{expected:?}");
            let saved = service.store().read(|repo| repo.exit_ip(&vpn())).await;
            assert_eq!(saved.unwrap(), None);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn silent_service_ends_within_the_budget() {
        let service = service();
        with_device(&service).await;
        service.fetcher().hang_pinned();
        let before = service.driver().state().rules.len();
        let started = tokio::time::Instant::now();
        let result = service.check_exit_ip(&vpn(), T0).await;
        assert_eq!(result, Err(IpCheckError::Timeout));
        assert_eq!(started.elapsed(), CHECK_BUDGET);
        assert_eq!(service.driver().state().rules.len(), before);
        assert!(
            service
                .driver()
                .state()
                .rules
                .iter()
                .all(|r| r.name != CHECK_RULE)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn network_error_is_a_failure_not_a_timeout() {
        let service = service();
        with_device(&service).await;
        let calls = answer(&service, || Err(FetchError::Network("down".into())));
        let result = service.check_exit_ip(&vpn(), T0).await;
        assert_eq!(result, Err(IpCheckError::Failed));
        assert_eq!(calls.load(Ordering::SeqCst), CHECK_ATTEMPTS);
    }

    #[tokio::test]
    async fn only_public_addresses_become_targets() {
        let service = service();
        with_device(&service).await;
        service
            .fetcher()
            .set_lookup("ifconfig.co", Ok((vec!["10.0.0.1".parse().unwrap()], 60)));
        let calls = answer(&service, || Ok(ANSWER.into()));
        let before = service.driver().state();
        assert_eq!(
            service.check_exit_ip(&vpn(), T0).await,
            Err(IpCheckError::Failed)
        );
        assert_eq!(service.driver().state(), before);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn answer_through_wan_is_retried() {
        let service = service();
        with_device(&service).await;
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        service
            .fetcher()
            .on_pinned(move |_, _| match counter.fetch_add(1, Ordering::SeqCst) {
                0 => Ok(format!(r#"{{"ip":"{WAN_IP}"}}"#)),
                _ => Ok(ANSWER.into()),
            });
        let info = service.check_exit_ip(&vpn(), T0).await.unwrap();
        assert_eq!(info.ip.to_string(), "203.0.113.9");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn answer_from_the_previous_check_is_retried() {
        let driver = FakeDriver::new(RouterState {
            networks: Vec::new(),
            clients: Vec::new(),
            exits: vec![
                exit(WAN, ExitKind::Wan, &[WAN_IP]),
                exit(VPN, ExitKind::WireGuard, &[]),
                exit("vpn2", ExitKind::WireGuard, &[]),
            ],
            rules: Vec::new(),
        });
        let fetcher = FakeFetcher::new();
        fetcher.set_lookup("ifconfig.co", Ok((vec!["8.8.8.8".parse().unwrap()], 60)));
        let service = Service::new(driver, fetcher, Store::open_memory());
        with_device(&service).await;
        answer(&service, || Ok(ANSWER.into()));
        let first = service.check_exit_ip(&vpn(), T0).await.unwrap();
        assert_eq!(first.ip.to_string(), "203.0.113.9");

        // The router still routes through the first exit's rule for a moment:
        // its address is not the second exit's.
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        service
            .fetcher()
            .on_pinned(move |_, _| match counter.fetch_add(1, Ordering::SeqCst) {
                0 => Ok(ANSWER.into()),
                _ => Ok(r#"{"ip":"198.51.100.20"}"#.into()),
            });
        let second = service
            .check_exit_ip(&ExitId("vpn2".into()), T0)
            .await
            .unwrap();
        assert_eq!(second.ip.to_string(), "198.51.100.20");
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // The same exit checked again may keep its address: the first answer
        // is taken.
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        service.fetcher().on_pinned(move |_, _| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(r#"{"ip":"198.51.100.20"}"#.into())
        });
        let again = service
            .check_exit_ip(&ExitId("vpn2".into()), T0)
            .await
            .unwrap();
        assert_eq!(again.ip.to_string(), "198.51.100.20");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn exits_may_share_an_address() {
        let driver = FakeDriver::new(RouterState {
            networks: Vec::new(),
            clients: Vec::new(),
            exits: vec![
                exit(WAN, ExitKind::Wan, &[WAN_IP]),
                exit(VPN, ExitKind::WireGuard, &[]),
                exit("vpn2", ExitKind::WireGuard, &[]),
            ],
            rules: Vec::new(),
        });
        let fetcher = FakeFetcher::new();
        fetcher.set_lookup("ifconfig.co", Ok((vec!["8.8.8.8".parse().unwrap()], 60)));
        let service = Service::new(driver, fetcher, Store::open_memory());
        with_device(&service).await;
        answer(&service, || Ok(ANSWER.into()));
        service.check_exit_ip(&vpn(), T0).await.unwrap();

        // The address stays long after the old rule is gone: it is the second exit's too.
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        service.fetcher().on_pinned(move |_, _| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(ANSWER.into())
        });
        let second = service
            .check_exit_ip(&ExitId("vpn2".into()), T0)
            .await
            .unwrap();
        assert_eq!(second.ip.to_string(), "203.0.113.9");
        assert_eq!(calls.load(Ordering::SeqCst), LINGERING_ANSWERS);
    }

    #[tokio::test(start_paused = true)]
    async fn the_previous_address_counts_only_in_a_row() {
        let driver = FakeDriver::new(RouterState {
            networks: Vec::new(),
            clients: Vec::new(),
            exits: vec![
                exit(WAN, ExitKind::Wan, &[WAN_IP]),
                exit(VPN, ExitKind::WireGuard, &[]),
                exit("vpn2", ExitKind::WireGuard, &[]),
            ],
            rules: Vec::new(),
        });
        let fetcher = FakeFetcher::new();
        fetcher.set_lookup("ifconfig.co", Ok((vec!["8.8.8.8".parse().unwrap()], 60)));
        let service = Service::new(driver, fetcher, Store::open_memory());
        with_device(&service).await;
        answer(&service, || Ok(ANSWER.into()));
        service.check_exit_ip(&vpn(), T0).await.unwrap();

        // The old address four times, but never twice in a row.
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        service.fetcher().on_pinned(move |_, _| {
            let ip = match counter.fetch_add(1, Ordering::SeqCst) {
                7 => "198.51.100.20",
                n if n % 2 == 0 => "203.0.113.9",
                _ => WAN_IP,
            };
            Ok(format!(r#"{{"ip":"{ip}"}}"#))
        });
        let second = service
            .check_exit_ip(&ExitId("vpn2".into()), T0)
            .await
            .unwrap();
        assert_eq!(second.ip.to_string(), "198.51.100.20");
    }

    #[tokio::test(start_paused = true)]
    async fn ip_check_uses_the_detected_device() {
        let mut state = RouterState {
            networks: Vec::new(),
            clients: vec![
                client("02:00:00:00:00:09", "192.0.2.9", true),
                client("02:00:00:00:00:01", "192.0.2.7", true),
            ],
            exits: vec![
                exit(WAN, ExitKind::Wan, &[WAN_IP]),
                exit(VPN, ExitKind::WireGuard, &[]),
            ],
            rules: vec![rule("r1", "Работа")],
        };
        state.clients[1].online = true;
        let driver = FakeDriver::new(state);
        let fetcher = FakeFetcher::new();
        let resolved = ["8.8.8.8"];
        let resolved = resolved.iter().map(|a| a.parse().unwrap()).collect();
        fetcher.set_lookup("ifconfig.co", Ok((resolved, 60)));
        let service = Arc::new(Service::new(driver, fetcher, Store::open_memory()));
        // Nothing saved: the MAC of this machine picks the client out of the list.
        service.set_local_facts(FixedFacts(Facts {
            macs: vec![device()],
            ips: vec!["192.0.2.9".parse().unwrap()],
        }));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (weak, log) = (Arc::downgrade(&service), seen.clone());
        service.fetcher().on_pinned(move |_, _| {
            let rules = weak.upgrade().unwrap().driver().state().rules;
            log.lock().unwrap().push(rules);
            Ok(ANSWER.into())
        });

        let info = service.check_exit_ip(&vpn(), T0).await.unwrap();
        assert_eq!(info.ip.to_string(), "203.0.113.9");

        let rules = &seen.lock().unwrap()[0];
        let check = rules.iter().find(|r| r.name == CHECK_RULE).unwrap();
        assert_eq!(check.sources, Members::some([], [device()]).unwrap());
    }

    #[tokio::test]
    async fn ip_check_needs_a_device_and_a_vpn() {
        let service = service();
        let calls = answer(&service, || Ok(ANSWER.into()));
        let before = service.driver().state();
        assert_eq!(
            service.check_exit_ip(&vpn(), T0).await,
            Err(IpCheckError::NoDevice)
        );
        with_device(&service).await;
        for id in [WAN, "nowhere"] {
            assert_eq!(
                service.check_exit_ip(&ExitId(id.into()), T0).await,
                Err(IpCheckError::NotVpn)
            );
        }
        assert_eq!(service.driver().state(), before);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(IpCheckError::NoDevice.code(), "no_device");
        assert_eq!(IpCheckError::NotVpn.code(), "not_vpn");
    }

    #[tokio::test]
    async fn leftover_check_rule_is_swept_and_never_imported() {
        let service = service_with(vec![rule("r1", "Работа"), rule("left", CHECK_RULE)]);
        let report = service.import_if_empty(T0).await.unwrap();
        assert_eq!(report.destinations, 1);
        let destinations = service.store().read(|repo| repo.destinations()).await;
        assert_eq!(destinations.unwrap().len(), 1);

        tick(&service, T0).await;
        let rules = service.driver().state().rules;
        let names: Vec<_> = rules.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Работа"]);
    }

    #[tokio::test]
    async fn a_refused_sweep_leaves_the_router_look_valid_an_unsure_one_does_not() {
        for (error, wrote) in [
            (DriverError::Rejected("no".into()), false),
            (DriverError::Conflict, false),
            (DriverError::Unavailable("timeout".into()), true),
            (DriverError::Unverified("read-back".into()), true),
        ] {
            let service = service_with(vec![rule("left", CHECK_RULE)]);
            service.driver().fail_next(FakeOp::Delete, error.clone());
            let state = service.observe(T0).await.unwrap();
            let before = service.write_count();

            service.sweep_checks(&state).await;

            assert_eq!(service.write_count() != before, wrote, "{error}");
        }
        let service = service_with(vec![rule("left", CHECK_RULE)]);
        let state = service.observe(T0).await.unwrap();
        let before = service.write_count();
        service.sweep_checks(&state).await;
        assert_ne!(
            service.write_count(),
            before,
            "a deletion that went through"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn vpn_import_checks_once_when_connected() {
        let service = service();
        with_device(&service).await;
        let calls = answer(&service, || Ok(ANSWER.into()));
        let vpn = NewVpn::WireGuard {
            name: "Новый".into(),
            config: "[Interface]\nPrivateKey = PLACEHOLDER\n".into(),
        };
        service.create_vpn(vpn, T0).await.unwrap();
        let state = service.driver().state();
        let new = state.exits.iter().find(|e| e.name == "Новый").unwrap();
        let new = new.id.clone();

        tick(&service, T0 + 30).await;
        assert_eq!(calls.load(Ordering::SeqCst), 0, "still connecting");

        service
            .driver()
            .set_exit_status(&new, ExitStatus::Connected);
        tick(&service, T0 + 60).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let saved = service.store().read(move |repo| repo.exit_ip(&new)).await;
        assert!(saved.unwrap().is_some());

        tick(&service, T0 + 90).await;
        tick(&service, T0 + 120).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn ip_check_journal_has_no_driver_text() {
        let service = service();
        with_device(&service).await;
        let refusal = DriverError::Rejected("PRIVATE".into());
        service.driver().fail_next(FakeOp::Create, refusal);
        assert_eq!(
            service.check_exit_ip(&vpn(), T0).await,
            Err(IpCheckError::Failed)
        );
        let events = service.events(None, 100).await.unwrap();
        let failed: Vec<_> = events
            .iter()
            .filter(|e| e.kind == "exit_ip_check_failed")
            .collect();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].object, format!("exit:{VPN}"));
        assert_eq!(failed[0].params["reason"], "failed");
        let all = format!("{events:?}");
        assert!(!all.contains("PRIVATE"), "{all}");
    }

    fn new_vpn(name: &str) -> NewVpn {
        NewVpn::WireGuard {
            name: name.into(),
            config: "[Interface]\nPrivateKey = PLACEHOLDER\n".into(),
        }
    }

    async fn pending(service: &Core) -> Vec<ExitId> {
        let list = service.store().read(|repo| repo.ip_checks_pending()).await;
        list.unwrap()
    }

    fn no_check_rule(service: &Core) -> bool {
        let rules = service.driver().state().rules;
        rules.iter().all(|r| r.name != CHECK_RULE)
    }

    #[tokio::test(start_paused = true)]
    async fn check_budget_covers_resolve() {
        let service = service();
        with_device(&service).await;
        service.fetcher().delay_resolve(Duration::from_secs(10));
        service.fetcher().hang_pinned();
        let started = tokio::time::Instant::now();
        let result = service.check_exit_ip(&vpn(), T0).await;
        assert_eq!(result, Err(IpCheckError::Timeout));
        assert!(started.elapsed() <= CHECK_BUDGET, "{:?}", started.elapsed());
        assert!(no_check_rule(&service));
    }

    #[tokio::test(start_paused = true)]
    async fn late_resolve_is_a_timeout_and_makes_no_rule() {
        let service = service();
        with_device(&service).await;
        service
            .fetcher()
            .delay_resolve(CHECK_BUDGET + Duration::from_secs(5));
        let calls = answer(&service, || Ok(ANSWER.into()));
        let before = service.driver().state();
        let result = service.check_exit_ip(&vpn(), T0).await;
        assert_eq!(result, Err(IpCheckError::Timeout));
        assert_eq!(service.driver().state(), before);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn unreadable_answer_is_not_retried() {
        let service = service();
        with_device(&service).await;
        let calls = answer(&service, || Ok("not json".into()));
        let result = service.check_exit_ip(&vpn(), T0).await;
        assert_eq!(result, Err(IpCheckError::Failed));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(no_check_rule(&service));
    }

    #[tokio::test(start_paused = true)]
    async fn refused_is_not_retried() {
        let service = service();
        with_device(&service).await;
        let calls = answer(&service, || Err(FetchError::Refused("no".into())));
        let result = service.check_exit_ip(&vpn(), T0).await;
        assert_eq!(result, Err(IpCheckError::Failed));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn network_error_is_retried() {
        let service = service();
        with_device(&service).await;
        let calls = answer(&service, || Err(FetchError::Network("down".into())));
        let result = service.check_exit_ip(&vpn(), T0).await;
        assert_eq!(result, Err(IpCheckError::Failed));
        assert_eq!(calls.load(Ordering::SeqCst), CHECK_ATTEMPTS);
    }

    #[tokio::test(start_paused = true)]
    async fn check_rule_left_is_journaled() {
        let service = service();
        with_device(&service).await;
        answer(&service, || Ok(ANSWER.into()));
        let refusal = DriverError::Rejected("PRIVATE".into());
        service.driver().fail_next(FakeOp::Delete, refusal);
        service.check_exit_ip(&vpn(), T0).await.unwrap();
        let events = service.events(None, 100).await.unwrap();
        let left: Vec<_> = events
            .iter()
            .filter(|e| e.kind == "check_rule_left")
            .collect();
        assert_eq!(left.len(), 1, "{events:?}");
        assert_eq!(left[0].level, Level::Warn);
        assert!(!format!("{events:?}").contains("PRIVATE"));
    }

    #[tokio::test]
    async fn new_vpn_found_by_new_id() {
        let service = service();
        // The router already has a VPN named like the new one.
        service.create_vpn(new_vpn("WG-A"), T0).await.unwrap();
        let state = service.driver().state();
        let ids: Vec<_> = state.exits.iter().filter(|e| e.name == "WG-A").collect();
        assert_eq!(ids.len(), 2);
        let new = ids.iter().find(|e| e.id.0.starts_with("fake-vpn")).unwrap();
        assert_eq!(pending(&service).await, vec![new.id.clone()]);
    }

    #[tokio::test]
    async fn two_new_vpns_with_one_name_mark_none() {
        let service = service();
        service.driver().double_next_vpn();
        service.create_vpn(new_vpn("wg"), T0).await.unwrap();
        let state = service.driver().state();
        assert_eq!(state.exits.iter().filter(|e| e.name == "wg").count(), 2);
        assert!(pending(&service).await.is_empty());
    }

    #[tokio::test]
    async fn delete_vpn_clears_pending() {
        let service = service();
        service.create_vpn(new_vpn("Новый"), T0).await.unwrap();
        let list = pending(&service).await;
        assert_eq!(list.len(), 1);
        service.delete_vpn(&list[0], T0).await.unwrap();
        assert!(pending(&service).await.is_empty());
    }

    #[tokio::test]
    async fn pending_cleared_by_a_delete_meanwhile_is_not_checked() {
        let service = service();
        with_device(&service).await;
        let calls = answer(&service, || Ok(ANSWER.into()));
        service.create_vpn(new_vpn("Новый"), T0).await.unwrap();
        let list = pending(&service).await;
        assert_eq!(list.len(), 1);
        service
            .driver()
            .set_exit_status(&list[0], ExitStatus::Connected);
        let state = service.driver().state();
        // `list` was read before the delete cleared the flag.
        service.delete_vpn(&list[0], T0).await.unwrap();
        let before = kinds(&service).await;
        service.check_pending(T0, &state, list).await;
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(kinds(&service).await, before);
    }

    #[tokio::test]
    async fn pending_survives_a_stale_state() {
        let service = service();
        with_device(&service).await;
        let calls = answer(&service, || Ok(ANSWER.into()));
        let stale = service.driver().state();
        service.create_vpn(new_vpn("Новый"), T0).await.unwrap();
        let list = pending(&service).await;
        assert_eq!(list.len(), 1);
        service.run_pending_checks(T0, &stale).await;
        assert_eq!(pending(&service).await, list);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn pending_of_missing_exit_is_dropped() {
        let service = service();
        with_device(&service).await;
        let calls = answer(&service, || Ok(ANSWER.into()));
        let ghost = ExitId("ghost".into());
        let flagged = ghost.clone();
        let marked = service
            .store()
            .write(move |repo| repo.set_ip_check_pending(&flagged, true))
            .await;
        marked.unwrap();
        assert_eq!(pending(&service).await, vec![ghost]);
        tick(&service, T0).await;
        assert!(pending(&service).await.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(kinds(&service).await.is_empty());
    }
}
