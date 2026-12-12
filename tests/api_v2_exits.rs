//! API v2 exit actions over a fake router: VPN import and delete, router
//! info and check, and no secret ever coming back.

#![cfg(feature = "fake-driver")]

mod common;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::{Harness, NOW, PASSWORD_HASH, cache_control, router_state, send};
use serde_json::json;
use unifork::{
    core::selfdev::{Endpoint, Facts, LocalFacts},
    driver::{DriverError, ExitKind, NewVpn, RouterClient, RouterInfo, fake::FakeOp},
    model::{ExitId, Mac, RuleId},
    store::Store,
};

/// Made-up WireGuard file; the keys are obvious placeholders.
const WG_CONFIG: &str = "[Interface]\nPrivateKey = PLACEHOLDER-PRIVATE-KEY\nAddress = 10.0.0.2/32\n[Peer]\nPublicKey = PLACEHOLDER-PUBLIC-KEY\nEndpoint = vpn.example.invalid:51820\nAllowedIPs = 0.0.0.0/0\n";

impl Harness {
    /// Imports a WireGuard exit named `name` and returns its router id.
    async fn import_vpn(&self, name: &str) -> String {
        let (status, body) = self
            .send(
                Method::POST,
                "/api/v2/exits",
                Some(json!({"kind": "wireguard", "name": name, "config": WG_CONFIG})),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        self.exit_id(name).expect("imported exit")
    }

    fn exit_id(&self, name: &str) -> Option<String> {
        self.driver()
            .state()
            .exits
            .into_iter()
            .find(|e| e.name == name)
            .map(|e| e.id.0)
    }

    async fn exit_label(&self, id: &str) -> Option<String> {
        let id = ExitId(id.into());
        self.app
            .core()
            .store()
            .read(move |repo| repo.exit_label(&id))
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn create_vpn_adds_an_exit() {
    let h = Harness::persistent().await;
    let id = h.import_vpn("Офис").await;
    let exit = h
        .driver()
        .state()
        .exits
        .into_iter()
        .find(|e| e.id.0 == id)
        .unwrap();
    assert_eq!(exit.kind, ExitKind::WireGuard);
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let exits = model["exits"].as_array().unwrap();
    assert_eq!(exits.len(), 3, "{model}");
    assert!(exits.iter().any(|e| e["id"] == id.as_str()), "{model}");
    assert_eq!(model["pending"], 0);

    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/exits",
            Some(json!({"kind": "ipsec", "name": "Другой", "config": WG_CONFIG})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/exits",
            Some(json!({"kind": "wireguard", "name": "  ", "config": WG_CONFIG})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    h.driver()
        .fail_next(FakeOp::CreateVpn, DriverError::Rejected("HTTP 400".into()));
    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/exits",
            Some(json!({"kind": "wireguard", "name": "Отказ", "config": WG_CONFIG})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert_eq!(h.driver().state().exits.len(), 3);
}

/// Importing touches only the router, like the toggle: no volume needed.
#[tokio::test]
async fn vpn_import_needs_no_storage() {
    let h = Harness::new(Store::open_memory()).await;
    h.import_vpn("Офис").await;
    let (status, body) = h.send(Method::DELETE, "/api/v2/exits/vpn1", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}

/// A label equal to the router's name is no label: the exit follows a rename.
#[tokio::test]
async fn label_equal_to_the_router_name_is_cleared() {
    let h = Harness::persistent().await;
    let id = h.import_vpn("Офис").await;
    let uri = format!("/api/v2/exits/{id}/label");
    for (label, stored) in [("Мой", Some("Мой")), ("  Офис ", None)] {
        let (status, body) = h
            .send(Method::PUT, &uri, Some(json!({"label": label})))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(h.exit_label(&id).await.as_deref(), stored);
    }
}

#[tokio::test]
async fn delete_vpn_removes_exit_and_label() {
    let h = Harness::persistent().await;
    let id = h.import_vpn("Временный").await;
    let uri = format!("/api/v2/exits/{id}");
    let (status, body) = h
        .send(
            Method::PUT,
            &format!("{uri}/label"),
            Some(json!({"label": "Мой"})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    h.driver().fail_next(
        FakeOp::DeleteVpn,
        DriverError::Unverified("read-back failed".into()),
    );
    let (status, body) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert_eq!(h.exit_label(&id).await.as_deref(), Some("Мой"));

    let (status, body) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(h.exit_id("Временный"), None);
    assert_eq!(h.exit_label(&id).await, None);
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["exits"].as_array().unwrap().len(), 2, "{model}");

    let (status, _) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// M5: a destination draft that is not applied yet still holds the exit; so
/// does an applied destination, even with a Delete draft over it, since its
/// rule stays on the router until the next apply.
#[tokio::test]
async fn delete_vpn_refused_while_a_draft_uses_it() {
    let h = Harness::persistent().await;
    let id = h.import_vpn("Запасной").await;
    let destination = h
        .create_destination(json!({
            "name": "Тест",
            "kind": "Addresses",
            "addresses": [{"value": "192.0.2.10"}],
        }))
        .await;
    let (status, body) = h
        .routing(destination, json!({"groups": [1], "exits": [id]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let uri = format!("/api/v2/exits/{id}");
    let (status, body) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "in_use", "{body}");
    assert_eq!(body["destinations"], json!([destination]), "{body}");
    assert!(h.exit_id("Запасной").is_some());

    let (status, body) = h
        .routing(destination, json!({"groups": [1], "exits": []}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (status, _) = h.send(Method::DELETE, "/api/v2/destinations/1", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = h.send(Method::DELETE, "/api/v2/exits/vpn1", None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["destinations"], json!([1, 2]), "{body}");
    assert!(h.exit_id("Tunnel").is_some());
}

#[tokio::test]
async fn delete_wan_is_refused() {
    let h = Harness::persistent().await;
    let (status, body) = h.send(Method::DELETE, "/api/v2/exits/wan1", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(h.exit_id("Internet").is_some());
    let (status, _) = h.send(Method::DELETE, "/api/v2/exits/missing", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Review Focus 2: the configuration and the OpenVPN credentials never come
/// back, neither in a router refusal nor in a refused request nor in `Debug`.
#[tokio::test]
async fn vpn_secrets_never_echo() {
    const PASSWORD: &str = "placeholder-password-0451";
    const USER: &str = "placeholder-user-0451";
    const REMOTE: &str = "remote vpn-0451.example.invalid 1194";
    let config = format!("client\ndev tun\n{REMOTE}\n<ca>\nPLACEHOLDER-CA\n</ca>\n");
    let secrets = [PASSWORD, USER, REMOTE, "PLACEHOLDER-CA"];
    let assert_clean = |text: &str| {
        for secret in secrets {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
    };
    let h = Harness::persistent().await;
    let body = json!({
        "kind": "openvpn", "name": "Провайдер", "config": config,
        "user": USER, "password": PASSWORD,
    });

    h.driver()
        .fail_next(FakeOp::CreateVpn, DriverError::Rejected("HTTP 400".into()));
    let (status, reply) = h
        .send(Method::POST, "/api/v2/exits", Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{reply}");
    assert_clean(&reply.to_string());

    for broken in [
        json!({"kind": "openvpn", "name": "Провайдер", "config": config, "user": USER, "password": 7}),
        json!({"kind": PASSWORD, "name": "Провайдер", "config": config}),
        json!({"kind": "openvpn", "name": "Провайдер", "config": [PASSWORD, REMOTE]}),
    ] {
        let (status, reply) = h.send(Method::POST, "/api/v2/exits", Some(broken)).await;
        assert!(status.is_client_error(), "{status} {reply}");
        assert_clean(&reply.to_string());
    }

    let vpn = NewVpn::OpenVpn {
        name: "Провайдер".into(),
        config,
        user: USER.into(),
        password: PASSWORD.into(),
    };
    let debug = format!("{vpn:?}");
    assert!(debug.contains("Провайдер"), "{debug}");
    assert_clean(&debug);
}

#[tokio::test]
async fn vpn_body_over_limit_is_413() {
    let h = Harness::persistent().await;
    let huge = "#".repeat(81 * 1024);
    let (status, _) = h
        .send(
            Method::POST,
            "/api/v2/exits",
            Some(json!({"kind": "wireguard", "name": "Большой", "config": huge})),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let big = "#".repeat(65 * 1024);
    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/exits",
            Some(json!({"kind": "wireguard", "name": "Большой", "config": big})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(h.exit_id("Большой"), None);
}

const SECRETS: [&str; 4] = [
    "TEST-TOKEN-0000",
    "TEST-PASSWORD-1111",
    PASSWORD_HASH,
    "TEST-SESSION-KEY-2222",
];

#[tokio::test]
async fn router_info_has_no_secrets() {
    let h = Harness::new(Store::open_memory()).await;
    h.driver().set_info(RouterInfo {
        kind: "UniFi".into(),
        controller: "https://192.0.2.1:8443".into(),
        site: "default".into(),
        auth: "token",
        ca_pinned: true,
    });
    let (status, body) = h.send(Method::GET, "/api/v2/router", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["kind"], "UniFi");
    assert_eq!(body["controller"], "https://192.0.2.1:8443");
    assert_eq!(body["site"], "default");
    assert_eq!(body["auth"], "token");
    assert_eq!(body["ca_pinned"], true);
    assert_eq!(body["capabilities"]["kill_switch"], true);
    let text = body.to_string();
    for secret in SECRETS {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    let (status, _) = send(&h.router, Method::GET, "/api/v2/router", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let request = Request::builder()
        .uri("/api/v2/router")
        .header(header::COOKIE, &h.cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        cache_control(&h, request).await.1.as_deref(),
        Some("no-store")
    );
}

#[tokio::test]
async fn router_check_counts_state() {
    let h = Harness::new(Store::open_memory()).await;
    // Warm the cache, then change the router behind it: the check must see it.
    h.app.state(NOW).await.unwrap();
    h.driver().external_delete(&RuleId("r2".into()));
    let (status, body) = h
        .send(Method::POST, "/api/v2/router/check", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({"ok": true, "networks": 1, "exits": 2, "rules": 1})
    );
    // The fresh state is what the cache holds now.
    let state = h.app.state(NOW).await.unwrap();
    assert_eq!(state.rules.len(), 1);
}

#[tokio::test]
async fn router_check_reports_unavailable() {
    let h = Harness::new(Store::open_memory()).await;
    h.driver().fail_next(
        FakeOp::Read,
        DriverError::Unavailable("connection refused".into()),
    );
    let (status, body) = h
        .send(Method::POST, "/api/v2/router/check", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], false);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("connection refused"),
        "{body}"
    );
    let text = body.to_string();
    for secret in SECRETS {
        assert!(!text.contains(secret), "{text}");
    }
    // The router recovers: the next check goes through.
    let (_, body) = h
        .send(Method::POST, "/api/v2/router/check", Some(json!({})))
        .await;
    assert_eq!(body["ok"], true, "{body}");
}

/// Local facts a test hands to the service.
struct FixedFacts(Facts);

impl LocalFacts for FixedFacts {
    fn gather(&self, _router: &Endpoint) -> Facts {
        self.0.clone()
    }
}

#[tokio::test]
async fn settings_router_reports_detected_device() {
    let mut state = router_state();
    state.clients = vec![
        RouterClient {
            mac: Mac::parse("02:00:00:00:00:09").unwrap(),
            name: Some("Phone".into()),
            ip: Some("192.0.2.9".parse().unwrap()),
            network: None,
            wired: false,
            online: true,
        },
        RouterClient {
            mac: Mac::parse("02:00:00:00:00:01").unwrap(),
            name: Some("UniFork host".into()),
            ip: Some("192.0.2.7".parse().unwrap()),
            network: None,
            wired: true,
            online: true,
        },
    ];
    let h = Harness::with_router(
        Store::open_memory(),
        unifork::fetch::fake::FakeFetcher::new(),
        state,
    )
    .await;
    // The machine's IP would match the phone; its MAC matches the host.
    h.app.core().set_local_facts(FixedFacts(Facts {
        macs: vec![Mac::parse("02:00:00:00:00:01").unwrap()],
        ips: vec!["192.0.2.9".parse().unwrap()],
    }));
    let (status, body) = h.send(Method::GET, "/api/v2/settings/router", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({
            "self_device": null,
            "detected": {
                "mac": "02:00:00:00:00:01",
                "name": "UniFork host",
                "ip": "192.0.2.7",
            },
        })
    );
}

#[tokio::test]
async fn settings_router_round_trip() {
    let h = Harness::persistent().await;
    let (status, body) = h.send(Method::GET, "/api/v2/settings/router", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"self_device": null, "detected": null}));

    let device = json!({"self_device": "02:00:00:00:00:01", "detected": null});
    let (status, body) = h
        .send(Method::PUT, "/api/v2/settings/router", Some(device.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = h.send(Method::GET, "/api/v2/settings/router", None).await;
    assert_eq!(body, device);

    let bad = json!({"self_device": "02:00:00:00:00"});
    let (status, _) = h
        .send(Method::PUT, "/api/v2/settings/router", Some(bad))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, body) = h.send(Method::GET, "/api/v2/settings/router", None).await;
    assert_eq!(body, device);

    let cleared = json!({"self_device": null, "detected": null});
    let (status, _) = h
        .send(
            Method::PUT,
            "/api/v2/settings/router",
            Some(cleared.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = h.send(Method::GET, "/api/v2/settings/router", None).await;
    assert_eq!(body, cleared);
}

#[tokio::test(start_paused = true)]
async fn ip_check_api_codes() {
    let h = Harness::persistent().await;
    let check = |id: &str| format!("/api/v2/exits/{id}/ip-check");
    let (status, body) = h.send(Method::POST, &check("vpn1"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "no_device");
    assert!(body["error"].is_string(), "{body}");

    let (status, _) = h
        .send(Method::POST, &check("nowhere"), Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let device = json!({"self_device": "02:00:00:00:00:01", "detected": null});
    h.send(Method::PUT, "/api/v2/settings/router", Some(device))
        .await;
    h.fetcher()
        .set_lookup("ifconfig.co", Ok((vec!["8.8.8.8".parse().unwrap()], 60)));
    h.fetcher().on_pinned(|_, _| {
        Ok(r#"{"ip":"203.0.113.9","country":"Netherlands","country_iso":"NL","city":"Amsterdam","asn_org":"Example Net"}"#.into())
    });
    let (status, body) = h.send(Method::POST, &check("vpn1"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ip"], "203.0.113.9");
    assert_eq!(body["country_iso"], "NL");
    assert!(body["checked_at"].as_i64().is_some(), "{body}");

    let (status, body) = h.send(Method::POST, &check("wan1"), Some(json!({}))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "not_vpn");

    // The model shows the result and the server next to the exit.
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let exits = model["exits"].as_array().unwrap();
    let vpn = exits.iter().find(|e| e["id"] == "vpn1").unwrap();
    assert_eq!(vpn["ip_info"]["ip"], "203.0.113.9");
    assert_eq!(vpn["server"], serde_json::Value::Null);
    let wan = exits.iter().find(|e| e["id"] == "wan1").unwrap();
    assert_eq!(wan["ip_info"], serde_json::Value::Null);
}

#[tokio::test]
async fn put_router_settings_requires_field() {
    let h = Harness::persistent().await;
    let device = json!({"self_device": "02:00:00:00:00:01", "detected": null});
    h.send(Method::PUT, "/api/v2/settings/router", Some(device.clone()))
        .await;
    let (status, body) = h
        .send(Method::PUT, "/api/v2/settings/router", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (_, body) = h.send(Method::GET, "/api/v2/settings/router", None).await;
    assert_eq!(body, device);
}

#[tokio::test]
async fn put_router_settings_null_clears() {
    let h = Harness::persistent().await;
    let device = json!({"self_device": "02:00:00:00:00:01", "detected": null});
    h.send(Method::PUT, "/api/v2/settings/router", Some(device))
        .await;
    let cleared = json!({"self_device": null, "detected": null});
    let (status, body) = h
        .send(
            Method::PUT,
            "/api/v2/settings/router",
            Some(cleared.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = h.send(Method::GET, "/api/v2/settings/router", None).await;
    assert_eq!(body, cleared);
}

#[tokio::test(start_paused = true)]
async fn ip_check_survives_client_drop() {
    let h = Harness::persistent().await;
    let device = json!({"self_device": "02:00:00:00:00:01", "detected": null});
    h.send(Method::PUT, "/api/v2/settings/router", Some(device))
        .await;
    h.fetcher()
        .set_lookup("ifconfig.co", Ok((vec!["8.8.8.8".parse().unwrap()], 60)));
    // The service never answers, so the check is still running (its rule is
    // on the router) when the client goes away.
    h.fetcher().hang_pinned();
    let request = h.send(Method::POST, "/api/v2/exits/vpn1/ip-check", Some(json!({})));
    tokio::select! {
        _ = request => panic!("the check should still be running"),
        () = h.fetcher().wait_for_pinned_request() => {}
    }
    let named = |h: &Harness| {
        let rules = h.driver().state().rules;
        rules.iter().any(|r| r.name == "UniFork check")
    };
    assert!(named(&h), "the rule is in place while the check runs");

    // A second check takes the same write lock. While it waits, Tokio advances
    // the paused clock to the first check's deadline and lets it finish cleanup.
    let (status, body) = h
        .send(Method::POST, "/api/v2/exits/wan1/ip-check", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "not_vpn");
    assert!(!named(&h), "the rule is removed");
    let events = h
        .app
        .core()
        .events(Some("exit:vpn1".into()), 100)
        .await
        .unwrap();
    assert!(
        events.iter().any(|event| {
            event.kind == "exit_ip_check_failed"
                && event
                    .params
                    .get("reason")
                    .is_some_and(|reason| reason == "timeout")
        }),
        "{events:?}"
    );
}
