use std::net::IpAddr;

use super::*;
use crate::{
    driver::{
        Capabilities, DriverError, ExitKind, ExitStatus, RouterExit, RouterNetwork, RouterState,
        RuleOrder,
        fake::{FakeDriver, FakeOp},
    },
    fetch::{FetchError, fake::FakeFetcher},
    model::{
        AddressValue, DomainMoved, DropReason, ExitId, GroupId, Members, NetworkId, Origin, Ports,
        Resolution, ResolutionStatus,
    },
    store::{Entity, Store},
};

const NOW: Timestamp = 1_000_000;
const LIST: &str = "https://lists.example.com/block.txt";

type TestService = Service<FakeDriver, FakeFetcher>;

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

fn value(text: &str) -> AddressValue {
    AddressValue::parse(text).unwrap()
}

fn network(id: &str, subnet: &str, dns: &[&str]) -> RouterNetwork {
    RouterNetwork {
        id: NetworkId(id.into()),
        name: id.into(),
        subnet: Some(subnet.into()),
        vlan: None,
        dhcp_dns: dns.iter().map(|d| ip(d)).collect(),
        local: true,
    }
}

fn exit(id: &str, kind: ExitKind, addresses: &[&str], peer: Option<&str>) -> RouterExit {
    RouterExit {
        id: ExitId(id.into()),
        name: id.into(),
        kind,
        enabled: true,
        status: ExitStatus::Connected,
        addresses: addresses.iter().map(|a| ip(a)).collect(),
        peer: peer.map(str::to_string),
        server: None,
    }
}

/// LAN 192.168.1.0/24 and guest 192.168.2.0/24; WAN 198.51.100.1; VPN server 198.51.100.7.
fn router_state(peer: &str) -> RouterState {
    RouterState {
        networks: vec![
            network("lan", "192.168.1.0/24", &["192.168.1.1"]),
            network("guest", "192.168.2.0/24", &["192.168.2.1", "192.168.1.1"]),
        ],
        clients: Vec::new(),
        exits: vec![
            exit("wan", ExitKind::Wan, &["198.51.100.1"], None),
            exit("vpn", ExitKind::WireGuard, &[], Some(peer)),
        ],
        rules: Vec::new(),
    }
}

fn service_with(driver: FakeDriver) -> TestService {
    let service = Service::new(driver, FakeFetcher::new(), Store::open_memory());
    service.allow_test_ranges();
    service
}

fn service() -> TestService {
    service_with(FakeDriver::new(router_state("198.51.100.7")))
}

fn destination(kind: DestinationKind) -> Destination {
    Destination {
        id: DestinationId(0),
        name: "Сайты".into(),
        kind,
        domains: Vec::new(),
        list_url: None,
        ports: Ports::default(),
        resolvers: Vec::new(),
        internal: false,
        read_only: None,
        groups: Default::default(),
        exits: Vec::new(),
        enabled: true,
        kill_switch: false,
    }
}

fn domains(names: &[&str]) -> Destination {
    Destination {
        domains: names.iter().map(|n| n.to_string()).collect(),
        ..destination(DestinationKind::Domains)
    }
}

fn list() -> Destination {
    Destination {
        list_url: Some(LIST.into()),
        ..destination(DestinationKind::List)
    }
}

async fn add(service: &TestService, d: Destination, entries: Vec<AddressEntry>) -> Destination {
    service
        .store()
        .write(move |repo| {
            let id = repo.save_destination_draft(None, d.clone(), entries)?;
            repo.promote(Entity::Destination(id))?;
            Ok(Destination { id, ..d })
        })
        .await
        .unwrap()
}

fn answer(service: &TestService, domain: &str, ips: &[&str], ttl: u32) {
    let ips = ips.iter().map(|i| ip(i)).collect();
    service.fetcher.set_lookup(domain, Ok((ips, ttl)));
}

fn serve_list(service: &TestService, text: &str) {
    service.fetcher.set_list(LIST, Ok(text.into()));
}

async fn current(service: &TestService, d: &Destination) -> Option<Resolution> {
    let (id, hash) = (d.id, config_hash(d).unwrap());
    service
        .store()
        .read(move |repo| repo.current_resolution(id, &hash))
        .await
        .unwrap()
}

async fn versions(service: &TestService, d: &Destination) -> Vec<Resolution> {
    let id = d.id;
    service
        .store()
        .read(move |repo| repo.resolutions(id))
        .await
        .unwrap()
}

async fn status(service: &TestService, d: &Destination) -> Option<RefreshStatus> {
    let id = d.id;
    service
        .store()
        .read(move |repo| repo.refresh_status(id))
        .await
        .unwrap()
}

fn values_of(entries: &[AddressEntry]) -> Vec<String> {
    entries.iter().map(|e| e.value.to_string()).collect()
}

fn reasons_of(dropped: &[Dropped]) -> Vec<(String, DropReason)> {
    dropped
        .iter()
        .map(|d| (d.value.clone(), d.reason))
        .collect()
}

#[tokio::test]
async fn first_refresh_creates_current_version() {
    let service = service();
    let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
    answer(&service, "a.example.com", &["192.0.2.1", "192.0.2.10"], 600);

    let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

    let version = current(&service, &d).await.expect("current version");
    assert_eq!(
        outcome,
        RefreshOutcome::NewCurrent(version.id, Ok(SyncReport::default()))
    );
    assert_eq!(
        values_of(&version.entries),
        ["192.0.2.1/32", "192.0.2.10/32"]
    );
    for entry in &version.entries {
        assert_eq!(entry.origin, Origin::Domain("a.example.com".into()));
        assert_eq!((entry.first_seen, entry.last_confirmed), (NOW, NOW));
    }
    let status = status(&service, &d).await.unwrap();
    assert_eq!(status.last_success, Some(NOW));
    assert_eq!(status.last_error, None);
    assert_eq!(status.next_due, NOW + 600);
}

#[tokio::test]
async fn same_set_only_touches_last_confirmed() {
    let service = service();
    let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
    answer(&service, "a.example.com", &["192.0.2.1"], 30);
    service.refresh_destination(d.id, NOW).await.unwrap();

    let later = NOW + 700;
    let outcome = service.refresh_destination(d.id, later).await.unwrap();

    assert_eq!(outcome, RefreshOutcome::Unchanged);
    assert_eq!(versions(&service, &d).await.len(), 1);
    let entry = &current(&service, &d).await.unwrap().entries[0];
    assert_eq!((entry.first_seen, entry.last_confirmed), (NOW, later));
    // A TTL below the minimum waits the minimum.
    assert_eq!(status(&service, &d).await.unwrap().next_due, later + 300);
}

#[tokio::test]
async fn list_garbage_is_dropped_with_reasons() {
    let service = service();
    let d = add(&service, list(), Vec::new()).await;
    serve_list(
        &service,
        "0.0.0.0/0\n127.0.0.1\n192.168.1.20\n198.51.100.7\n\
         0.0.0.0 ads.example.com\n<b>x</b>\n203.0.113.0/24\n",
    );
    answer(&service, "ads.example.com", &["192.0.2.50"], 300);

    let preview = service.preview(&d, NOW).await.unwrap();

    let expected = [
        ("<b>x</b>".to_string(), DropReason::Unparsable),
        ("0.0.0.0/0".to_string(), DropReason::Unroutable),
        ("127.0.0.1/32".to_string(), DropReason::Loopback),
        ("192.168.1.20/32".to_string(), DropReason::RouterLan),
        ("198.51.100.7/32".to_string(), DropReason::VpnPeer),
    ];
    let by_value = |mut pairs: Vec<(String, DropReason)>| {
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs
    };
    let sorted = by_value(expected.to_vec());
    assert_eq!(by_value(reasons_of(&preview.dropped)), sorted);
    assert!(preview.errors.is_empty(), "{:?}", preview.errors);
    assert!(!preview.over_limit);
    let entries: Vec<(String, Origin)> = preview
        .entries
        .iter()
        .map(|e| (e.value.to_string(), e.origin.clone()))
        .collect();
    assert_eq!(
        entries,
        [
            (
                "192.0.2.50/32".to_string(),
                Origin::List {
                    domain: Some("ads.example.com".into())
                }
            ),
            ("203.0.113.0/24".to_string(), Origin::List { domain: None }),
        ]
    );
    assert!(
        versions(&service, &d).await.is_empty(),
        "preview stores nothing"
    );

    service.refresh_destination(d.id, NOW).await.unwrap();
    let version = current(&service, &d).await.unwrap();
    assert_eq!(version.entries, preview.entries);
    assert_eq!(by_value(reasons_of(&version.dropped)), sorted);
}

#[tokio::test]
async fn failed_domain_keeps_previous_addresses() {
    let service = service();
    let d = add(
        &service,
        domains(&["a.example.com", "b.example.com"]),
        Vec::new(),
    )
    .await;
    answer(&service, "a.example.com", &["192.0.2.1"], 600);
    answer(&service, "b.example.com", &["192.0.2.20"], 600);
    service.refresh_destination(d.id, NOW).await.unwrap();

    let later = NOW + 600;
    answer(&service, "a.example.com", &["192.0.2.5"], 600);
    service
        .fetcher
        .set_lookup("b.example.com", Err(FetchError::Timeout));
    let outcome = service.refresh_destination(d.id, later).await.unwrap();

    let version = current(&service, &d).await.unwrap();
    assert_eq!(
        outcome,
        RefreshOutcome::NewCurrent(version.id, Ok(SyncReport::default()))
    );
    let kept: Vec<(String, Timestamp)> = version
        .entries
        .iter()
        .map(|e| (e.value.to_string(), e.last_confirmed))
        .collect();
    assert_eq!(
        kept,
        [
            ("192.0.2.5/32".to_string(), later),
            ("192.0.2.20/32".to_string(), NOW)
        ]
    );
    let status = status(&service, &d).await.unwrap();
    assert!(status.last_error.unwrap().contains("b.example.com"));
    assert_eq!(status.next_due, later + 300, "errors retry soon");
}

#[tokio::test]
async fn sharp_shrink_is_held() {
    let service = service();
    let d = add(&service, list(), Vec::new()).await;
    // Even addresses never merge into a wider network.
    let hundred: Vec<String> = (0..100).map(|i| format!("203.0.113.{}", i * 2)).collect();
    serve_list(&service, &hundred.join("\n"));
    service.refresh_destination(d.id, NOW).await.unwrap();
    let before = current(&service, &d).await.unwrap();
    assert_eq!(before.entries.len(), 100);

    serve_list(&service, "203.0.113.2");
    let outcome = service.refresh_destination(d.id, NOW + 3600).await.unwrap();

    let RefreshOutcome::Held(held, reason) = outcome else {
        panic!("expected Held, got {outcome:?}");
    };
    assert_eq!(
        reason,
        Reason::SharpChange {
            before: 100,
            after: 1
        }
    );
    assert_eq!(current(&service, &d).await.unwrap().id, before.id);
    let versions = versions(&service, &d).await;
    let held = versions.iter().find(|v| v.id == held).unwrap();
    assert_eq!(
        held.status,
        ResolutionStatus::Held("sharp change: 100 before, 1 now".into())
    );
    assert_eq!(values_of(&held.entries), ["203.0.113.2/32"]);
}

#[tokio::test]
async fn html_page_keeps_last_good_set() {
    let service = service();
    let d = add(&service, list(), Vec::new()).await;
    serve_list(&service, "192.0.2.1\n192.0.2.3\n");
    service.refresh_destination(d.id, NOW).await.unwrap();
    let good = current(&service, &d).await.unwrap();

    // Only rejected lines: a broken download, not an empty set.
    serve_list(&service, "<html><body>Not found</body></html>\n");
    let preview = service.preview(&d, NOW + 3600).await.unwrap();
    assert_eq!(preview.dropped[0].reason, DropReason::Unparsable);
    assert!(!preview.errors.is_empty());
    let outcome = service.refresh_destination(d.id, NOW + 3600).await.unwrap();

    assert!(matches!(outcome, RefreshOutcome::Failed(_)), "{outcome:?}");
    assert_eq!(current(&service, &d).await.unwrap(), good);
    assert_eq!(versions(&service, &d).await.len(), 1);
    let status = status(&service, &d).await.unwrap();
    assert_eq!(status.last_success, Some(NOW));
    assert!(status.last_error.is_some());

    // Lines that parse but are all guarded away: an empty set, held.
    serve_list(&service, "192.168.1.5\n");
    for at in [NOW + 7200, NOW + 10_800] {
        let outcome = service.refresh_destination(d.id, at).await.unwrap();
        assert!(matches!(outcome, RefreshOutcome::Held(..)), "{outcome:?}");
    }
    let versions = versions(&service, &d).await;
    assert_eq!(versions.len(), 2, "the same held set stays one version");
    assert_eq!(current(&service, &d).await.unwrap().id, good.id);
}

#[tokio::test]
async fn merged_address_of_failed_domain_survives() {
    let service = service();
    let d = add(
        &service,
        domains(&["a.example.com", "b.example.com"]),
        Vec::new(),
    )
    .await;
    answer(&service, "a.example.com", &["192.0.2.4"], 600);
    answer(&service, "b.example.com", &["192.0.2.5"], 600);
    service.refresh_destination(d.id, NOW).await.unwrap();
    assert_eq!(
        values_of(&current(&service, &d).await.unwrap().entries),
        ["192.0.2.4/31"]
    );

    service
        .fetcher
        .set_lookup("b.example.com", Err(FetchError::Timeout));
    let outcome = service.refresh_destination(d.id, NOW + 600).await.unwrap();

    assert_eq!(outcome, RefreshOutcome::Unchanged);
    assert_eq!(
        values_of(&current(&service, &d).await.unwrap().entries),
        ["192.0.2.4/31"]
    );
}

#[tokio::test]
async fn settled_set_retires_held_version() {
    let service = service();
    let d = add(&service, list(), Vec::new()).await;
    let hundred: Vec<String> = (0..100).map(|i| format!("203.0.113.{}", i * 2)).collect();
    let hundred = hundred.join("\n");
    serve_list(&service, &hundred);
    service.refresh_destination(d.id, NOW).await.unwrap();
    let status_of =
        |versions: &[Resolution], id| versions.iter().find(|v| v.id == id).unwrap().status.clone();

    // A blip held, then the old set again: nothing waits any more.
    serve_list(&service, "203.0.113.2");
    let RefreshOutcome::Held(blip, _) = service.refresh_destination(d.id, NOW + 10).await.unwrap()
    else {
        panic!("expected Held");
    };
    serve_list(&service, &hundred);
    let outcome = service.refresh_destination(d.id, NOW + 20).await.unwrap();
    assert_eq!(outcome, RefreshOutcome::Unchanged);
    assert_eq!(
        status_of(&versions(&service, &d).await, blip),
        ResolutionStatus::Previous
    );

    // A blip held, then an ordinary new set: the held one is retired too.
    serve_list(&service, "203.0.113.2");
    let RefreshOutcome::Held(blip, _) = service.refresh_destination(d.id, NOW + 30).await.unwrap()
    else {
        panic!("expected Held");
    };
    serve_list(&service, &format!("{hundred}\n203.0.113.201"));
    let outcome = service.refresh_destination(d.id, NOW + 40).await.unwrap();
    assert!(
        matches!(outcome, RefreshOutcome::NewCurrent(..)),
        "{outcome:?}"
    );
    assert_eq!(
        status_of(&versions(&service, &d).await, blip),
        ResolutionStatus::Previous
    );
}

#[tokio::test]
async fn new_held_supersedes_older_held() {
    let service = service();
    let d = add(&service, list(), Vec::new()).await;
    let even = |count: u32, base: u32| {
        (0..count)
            .map(|i| format!("203.0.113.{}", base + i * 2))
            .collect::<Vec<_>>()
            .join("\n")
    };
    serve_list(&service, &even(4, 0));
    service.refresh_destination(d.id, NOW).await.unwrap();
    let good = current(&service, &d).await.unwrap();

    serve_list(&service, &even(20, 100));
    let first = service.refresh_destination(d.id, NOW + 10).await.unwrap();
    serve_list(&service, &even(30, 101));
    let second = service.refresh_destination(d.id, NOW + 20).await.unwrap();

    let (RefreshOutcome::Held(first, _), RefreshOutcome::Held(second, _)) = (first, second) else {
        panic!("expected two held versions");
    };
    assert_ne!(first, second);
    let versions = versions(&service, &d).await;
    let status_of = |id| versions.iter().find(|v| v.id == id).unwrap().status.clone();
    assert!(matches!(status_of(second), ResolutionStatus::Held(_)));
    assert_eq!(status_of(first), ResolutionStatus::Previous);
    assert_eq!(status_of(good.id), ResolutionStatus::Current);
}

#[tokio::test]
async fn broken_download_or_too_many_domains_fail_and_keep_current() {
    let service = service();
    let d = add(&service, list(), Vec::new()).await;
    serve_list(&service, "192.0.2.1\n");
    service.refresh_destination(d.id, NOW).await.unwrap();
    let good = current(&service, &d).await.unwrap();

    service.fetcher.set_list(LIST, Err(FetchError::TooLarge));
    let outcome = service.refresh_destination(d.id, NOW + 10).await.unwrap();
    assert!(matches!(outcome, RefreshOutcome::Failed(_)), "{outcome:?}");

    let many: Vec<String> = (0..1001).map(|i| format!("h{i}.example.com")).collect();
    serve_list(&service, &many.join("\n"));
    let outcome = service.refresh_destination(d.id, NOW + 20).await.unwrap();
    let RefreshOutcome::Failed(reason) = outcome else {
        panic!("expected Failed, got {outcome:?}");
    };
    assert!(reason.contains("1000"), "{reason}");

    assert_eq!(current(&service, &d).await.unwrap(), good);
    assert_eq!(versions(&service, &d).await.len(), 1);
    let status = status(&service, &d).await.unwrap();
    assert_eq!(status.last_success, Some(NOW));
    assert_eq!(status.last_error, Some(reason));
    assert_eq!(status.next_due, NOW + 20 + 300);
}

#[tokio::test]
async fn over_router_limit_is_held() {
    let caps = Capabilities {
        kill_switch: true,
        router_domains: true,
        rule_order: RuleOrder::Undocumented,
        max_addresses: 2,
    };
    let service = service_with(FakeDriver::with_capabilities(
        router_state("198.51.100.7"),
        caps,
    ));
    let d = add(&service, list(), Vec::new()).await;
    serve_list(&service, "192.0.2.1\n192.0.2.3\n192.0.2.5\n");

    assert!(service.preview(&d, NOW).await.unwrap().over_limit);
    let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

    let RefreshOutcome::Held(_, reason) = outcome else {
        panic!("expected Held, got {outcome:?}");
    };
    assert_eq!(reason, Reason::OverRouterLimit);
    assert!(current(&service, &d).await.is_none());
}

#[tokio::test]
async fn resolver_priority_destination_then_settings_then_dhcp() {
    let service = service();
    let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
    answer(&service, "a.example.com", &["192.0.2.1"], 600);
    let last_servers = |service: &TestService| service.fetcher.servers_used().pop().unwrap();

    // Not used by any group: DNS of every local network, without repeats.
    service.refresh_destination(d.id, NOW).await.unwrap();
    assert_eq!(
        last_servers(&service),
        [ip("192.168.1.1"), ip("192.168.2.1")]
    );

    // Used by a guest-only group: that network's DNS.
    let id = d.id;
    service
        .store()
        .write(move |repo| {
            let members = Members::some([NetworkId("guest".into())], [])
                .map_err(|e| StoreError::Invalid(e.to_string()))?;
            let g: GroupId = repo.save_group_draft(None, "Гости".into(), members)?;
            repo.promote(Entity::Group(g))?;
            repo.save_routing(
                id,
                BTreeSet::from([g]),
                vec![ExitId("vpn".into())],
                true,
                false,
            )?;
            repo.promote(Entity::Destination(id))
        })
        .await
        .unwrap();
    service.refresh_destination(d.id, NOW).await.unwrap();
    assert_eq!(
        last_servers(&service),
        [ip("192.168.2.1"), ip("192.168.1.1")]
    );

    // Settings come before DHCP.
    let settings = RefreshSettings {
        resolvers: vec![ip("192.0.2.53")],
        ..RefreshSettings::default()
    };
    service
        .store()
        .write(move |repo| save_settings(repo, &settings))
        .await
        .unwrap();
    service.refresh_destination(d.id, NOW).await.unwrap();
    assert_eq!(last_servers(&service), [ip("192.0.2.53")]);

    // The destination's own resolvers come first.
    let own = Destination {
        resolvers: vec![ip("198.51.100.53")],
        ..d.clone()
    };
    service.preview(&own, NOW).await.unwrap();
    assert_eq!(last_servers(&service), [ip("198.51.100.53")]);
}

#[tokio::test]
async fn router_unavailable_records_failure_without_creating_a_version() {
    let service = service();
    let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
    answer(&service, "a.example.com", &["192.0.2.1"], 600);
    service
        .driver()
        .fail_next(FakeOp::Read, DriverError::Unavailable("offline".into()));

    let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

    assert_eq!(
        outcome,
        RefreshOutcome::Failed("router unavailable — the protections cannot be checked".into())
    );
    assert!(versions(&service, &d).await.is_empty());
    let freshness = status(&service, &d).await.unwrap();
    assert_eq!(freshness.last_attempt, NOW);
    assert_eq!(freshness.last_success, None);
    assert_eq!(freshness.last_error.as_deref(), Some(ROUTER_UNAVAILABLE));
    assert_eq!(
        freshness.next_due,
        NOW + i64::from(RefreshSettings::default().ttl_min.min(RETRY_SECONDS))
    );
    assert!(
        service.fetcher.servers_used().is_empty(),
        "nothing resolved"
    );
}

#[tokio::test]
async fn vpn_peer_hostname_is_resolved_for_guards() {
    let service = service_with(FakeDriver::new(router_state("vpn.example.net")));
    let d = add(&service, list(), Vec::new()).await;
    serve_list(&service, "198.51.100.8\n192.0.2.1\n");

    let unresolved = service.preview(&d, NOW).await.unwrap();
    assert_eq!(
        values_of(&unresolved.entries),
        ["192.0.2.1/32", "198.51.100.8/32"]
    );
    assert!(unresolved.errors[0].contains("vpn.example.net"));

    answer(&service, "vpn.example.net", &["198.51.100.8"], 300);
    let resolved = service.preview(&d, NOW).await.unwrap();
    assert_eq!(values_of(&resolved.entries), ["192.0.2.1/32"]);
    assert_eq!(
        reasons_of(&resolved.dropped),
        [("198.51.100.8/32".to_string(), DropReason::VpnPeer)]
    );
    assert!(resolved.errors.is_empty());
}

#[tokio::test]
async fn list_over_the_domain_limit_fails_fast() {
    let service = service();
    let d = add(&service, list(), Vec::new()).await;
    let text: String = (0..60_000).map(|i| format!("h{i}.example.com\n")).collect();
    serve_list(&service, &text);

    let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

    let RefreshOutcome::Failed(reason) = outcome else {
        panic!("expected a failure, got {outcome:?}");
    };
    assert!(reason.contains("60000"), "{reason}");
    assert!(
        service.fetcher.servers_used().is_empty(),
        "nothing resolved"
    );
}

#[tokio::test]
async fn unresolved_vpn_peer_fails_the_refresh() {
    let service = service_with(FakeDriver::new(router_state("vpn.example.net")));
    let d = add(&service, list(), Vec::new()).await;
    serve_list(&service, "198.51.100.8\n192.0.2.1\n");

    let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

    let RefreshOutcome::Failed(reason) = outcome else {
        panic!("expected a failure, got {outcome:?}");
    };
    assert!(reason.contains("vpn.example.net"), "{reason}");
    assert!(current(&service, &d).await.is_none());
    let saved = status(&service, &d).await.unwrap();
    assert!(saved.last_error.is_some());
}

/// A server name that resolves to no address leaves the guard as blind as one
/// that does not resolve.
#[tokio::test]
async fn vpn_peer_with_no_addresses_fails_the_refresh() {
    let service = service_with(FakeDriver::new(router_state("vpn.example.net")));
    service
        .fetcher()
        .set_lookup("vpn.example.net", Ok((Vec::new(), 60)));
    let d = add(&service, list(), Vec::new()).await;
    serve_list(&service, "198.51.100.8\n192.0.2.1\n");

    let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

    let RefreshOutcome::Failed(reason) = outcome else {
        panic!("expected a failure, got {outcome:?}");
    };
    assert!(reason.contains("vpn.example.net: no addresses"), "{reason}");
    assert!(current(&service, &d).await.is_none());
}

#[tokio::test]
async fn watch_domain_reports_moved_address() {
    let service = service();
    let watched = |text: &str, domain: &str| AddressEntry {
        value: value(text),
        origin: Origin::Manual,
        comment: String::new(),
        first_seen: 0,
        last_confirmed: 0,
        watch_domain: Some(domain.into()),
    };
    let d = add(
        &service,
        destination(DestinationKind::Addresses),
        vec![
            watched("192.0.2.1", "a.example.com"),
            watched("192.0.2.2", "b.example.com"),
        ],
    )
    .await;
    answer(&service, "a.example.com", &["192.0.2.1"], 300);
    answer(&service, "b.example.com", &["192.0.2.9"], 300);

    let outcome = service.refresh_destination(d.id, NOW).await.unwrap();

    assert_eq!(outcome, RefreshOutcome::Unchanged);
    assert!(versions(&service, &d).await.is_empty());
    let status = status(&service, &d).await.unwrap();
    assert_eq!(
        status.domain_moved,
        [DomainMoved {
            value: value("192.0.2.2"),
            domain: "b.example.com".into(),
            now: vec![ip("192.0.2.9")],
        }]
    );
    assert_eq!(status.next_due, NOW + 3600);
    assert!(service.driver().state().rules.is_empty());
}

fn ids(run: &DueRun) -> Vec<DestinationId> {
    run.refreshed.iter().map(|(id, _)| *id).collect()
}

#[tokio::test]
async fn refresh_due_picks_only_due_destinations() {
    let service = service();
    let quick = add(&service, domains(&["a.example.com"]), Vec::new()).await;
    let medium = add(&service, domains(&["b.example.com"]), Vec::new()).await;
    let slow = add(&service, domains(&["c.example.com"]), Vec::new()).await;
    // Kinds and destinations that are never refreshed leave no status behind.
    let idle = add(
        &service,
        destination(DestinationKind::Addresses),
        Vec::new(),
    )
    .await;
    let everything = add(
        &service,
        destination(DestinationKind::Everything),
        Vec::new(),
    )
    .await;
    answer(&service, "a.example.com", &["192.0.2.1"], 300);
    answer(&service, "b.example.com", &["192.0.2.2"], 1000);
    answer(&service, "c.example.com", &["192.0.2.3"], 3000);

    let first = service.refresh_due(NOW).await.unwrap();
    assert_eq!(ids(&first), [quick.id, medium.id, slow.id]);
    let early = service.refresh_due(NOW + 299).await.unwrap();
    assert_eq!(early, DueRun::default());
    let second = service.refresh_due(NOW + 400).await.unwrap();
    assert_eq!(ids(&second), [quick.id]);
    let third = service.refresh_due(NOW + 1100).await.unwrap();
    assert_eq!(ids(&third), [quick.id, medium.id]);

    assert!(status(&service, &idle).await.is_none());
    assert!(status(&service, &everything).await.is_none());
}

#[tokio::test]
async fn watched_addresses_are_due_like_domains() {
    let service = service();
    let watched = AddressEntry {
        value: value("192.0.2.1"),
        origin: Origin::Manual,
        comment: String::new(),
        first_seen: 0,
        last_confirmed: 0,
        watch_domain: Some("a.example.com".into()),
    };
    let d = add(
        &service,
        destination(DestinationKind::Addresses),
        vec![watched],
    )
    .await;
    answer(&service, "a.example.com", &["192.0.2.1"], 300);

    let run = service.refresh_due(NOW).await.unwrap();

    assert_eq!(run.refreshed, [(d.id, RefreshOutcome::Unchanged)]);
}

#[tokio::test]
async fn new_config_is_due_immediately() {
    let service = service();
    let d = add(&service, domains(&["a.example.com"]), Vec::new()).await;
    answer(&service, "a.example.com", &["192.0.2.1"], 3000);
    answer(&service, "b.example.com", &["192.0.2.2"], 3000);
    service.refresh_due(NOW).await.unwrap();
    assert!(
        service
            .refresh_due(NOW + 1)
            .await
            .unwrap()
            .refreshed
            .is_empty()
    );

    let id = d.id;
    service
        .edit(move |repo| {
            let draft = Destination {
                id,
                ..domains(&["b.example.com"])
            };
            repo.save_destination_draft(Some(id), draft, Vec::new())?;
            Ok(())
        })
        .await
        .unwrap();
    let run = service.refresh_due(NOW + 2).await.unwrap();

    assert_eq!(ids(&run), [d.id]);
    assert!(matches!(run.refreshed[0].1, RefreshOutcome::NewCurrent(..)));
}

#[tokio::test]
async fn invalid_settings_are_rejected() {
    let service = service();
    let defaults = RefreshSettings::default;
    let bad = [
        RefreshSettings {
            ttl_min: 59,
            ..defaults()
        },
        RefreshSettings {
            ttl_min: 600,
            ttl_max: 300,
            ..defaults()
        },
        RefreshSettings {
            ttl_max: 86_401,
            ..defaults()
        },
        RefreshSettings {
            list_minutes: 4,
            ..defaults()
        },
        RefreshSettings {
            list_minutes: 1441,
            ..defaults()
        },
        RefreshSettings {
            shrink: 0.0,
            ..defaults()
        },
        RefreshSettings {
            shrink: 1.0,
            ..defaults()
        },
        RefreshSettings {
            grow: 1.0,
            ..defaults()
        },
        RefreshSettings {
            grow: f64::NAN,
            ..defaults()
        },
        RefreshSettings {
            widest_v4: 33,
            ..defaults()
        },
        RefreshSettings {
            widest_v6: 129,
            ..defaults()
        },
        RefreshSettings {
            keep_count: 0,
            ..defaults()
        },
        RefreshSettings {
            resolvers: (1..=6).map(|n| ip(&format!("192.0.2.{n}"))).collect(),
            ..defaults()
        },
    ];
    for settings in bad {
        let result = service.set_refresh_settings(settings.clone()).await;
        assert!(
            matches!(result, Err(CoreError::Store(StoreError::Invalid(_)))),
            "{settings:?}: {result:?}"
        );
    }
    assert_eq!(service.refresh_settings().await.unwrap(), defaults());

    let good = RefreshSettings {
        ttl_min: 60,
        ttl_max: 86_400,
        list_minutes: 5,
        widest_v4: 32,
        widest_v6: 128,
        keep_count: 1,
        resolvers: (1..=5).map(|n| ip(&format!("192.0.2.{n}"))).collect(),
        ..defaults()
    };
    service.set_refresh_settings(good.clone()).await.unwrap();
    assert_eq!(service.refresh_settings().await.unwrap(), good);
}

#[test]
fn due_and_stale_follow_settings() {
    use DestinationKind::{Addresses, Domains, Everything, List, RouterDomains};
    let status = RefreshStatus {
        config_hash: "h".into(),
        last_attempt: NOW,
        last_success: Some(NOW),
        last_error: None,
        next_due: NOW + 600,
        domain_moved: Vec::new(),
    };
    assert!(due(Domains, None, "h", NOW));
    assert!(due(Addresses, None, "", NOW));
    assert!(!due(Domains, Some(&status), "h", NOW + 599));
    assert!(due(Domains, Some(&status), "h", NOW + 600));
    assert!(
        due(List, Some(&status), "other", NOW),
        "a new config is due at once"
    );
    assert!(!due(Everything, None, "h", NOW));
    assert!(!due(RouterDomains, None, "h", NOW));

    let s = RefreshSettings {
        list_minutes: 10,
        ..RefreshSettings::default()
    };
    // Domains: three times ttl_max (3600 s).
    assert!(!is_stale(&status, &s, Domains, NOW + 3 * 3600));
    assert!(is_stale(&status, &s, Domains, NOW + 3 * 3600 + 1));
    // Lists: three times list_minutes.
    assert!(!is_stale(&status, &s, List, NOW + 1800));
    assert!(is_stale(&status, &s, List, NOW + 1801));
    assert!(!is_stale(&status, &s, Everything, NOW + 1_000_000));
    let never = RefreshStatus {
        last_success: None,
        ..status
    };
    assert!(is_stale(&never, &s, Domains, NOW));
}

#[tokio::test]
async fn settings_default_until_saved() {
    let store = Store::open_memory();
    let loaded = store.read(load_settings).await.unwrap();
    assert_eq!(loaded, RefreshSettings::default());
    let custom = RefreshSettings {
        list_minutes: 15,
        ..RefreshSettings::default()
    };
    let saved = custom.clone();
    store
        .write(move |repo| save_settings(repo, &saved))
        .await
        .unwrap();
    assert_eq!(store.read(load_settings).await.unwrap(), custom);
}
