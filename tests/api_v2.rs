//! API v2 over a fake router: session checks, import, drafts, plan and apply.

#![cfg(feature = "fake-driver")]

mod common;

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::{
    Harness, NOW, PASSWORD, PASSWORD_HASH, cache_control, group_id, router_state, rule, send,
    temp_db,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use unifork::{
    core::Service,
    driver::{
        DriverError, RuleTarget,
        fake::{FakeDriver, FakeOp},
    },
    fetch::fake::FakeFetcher,
    model::{AddressValue, ExitId, Members, NetworkId, Ports, RuleId},
    store::Store,
    web::{App, Auth},
};

#[tokio::test]
async fn requires_session() {
    let h = Harness::persistent().await;
    for (method, uri) in [
        (Method::GET, "/api/v2/model"),
        (Method::GET, "/api/v2/plan"),
        (Method::POST, "/api/v2/plan/discard"),
    ] {
        let (status, _) = send(&h.router, method, uri, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
    }
    let forged = "__Host-unifork_session=4102444800.bogus";
    let (status, _) = send(&h.router, Method::GET, "/api/v2/model", None, Some(forged)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn session_returns_user() {
    let h = Harness::persistent().await;
    let (status, body) = h.send(Method::GET, "/api/v2/session", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"user": "admin"}));
}

#[tokio::test]
async fn session_requires_login() {
    let h = Harness::persistent().await;
    let (status, _) = send(&h.router, Method::GET, "/api/v2/session", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// `POST /login` with a form body and an optional `Sec-Fetch-Site`.
async fn sign_in(
    h: &Harness,
    user: &str,
    password: &str,
    site: Option<&str>,
) -> axum::response::Response {
    let form = format!("user={user}&password={}", password.replace(' ', "+"));
    let mut request =
        Request::post("/login").header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(site) = site {
        request = request.header("sec-fetch-site", site);
    }
    let request = request.body(Body::from(form)).unwrap();
    h.router.clone().oneshot(request).await.unwrap()
}

/// The `name=value` part of a response's `Set-Cookie`.
fn set_cookie(response: &axum::response::Response) -> String {
    let header = response.headers()[header::SET_COOKIE].to_str().unwrap();
    header.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn the_right_password_signs_in_and_sign_out_drops_the_cookie() {
    let h = Harness::persistent().await;

    let response = sign_in(&h, "admin", PASSWORD, Some("same-origin")).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/");
    let cookie = set_cookie(&response);
    let (status, body) = send(
        &h.router,
        Method::GET,
        "/api/v2/session",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"user": "admin"}));

    let request = Request::post("/logout")
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let response = h.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/login");
    let cleared = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cleared.contains("Max-Age=0"), "{cleared}");
    let (status, _) = send(
        &h.router,
        Method::GET,
        "/api/v2/session",
        None,
        Some(&set_cookie(&response)),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_wrong_user_or_password_shows_the_form_again_without_a_session() {
    let h = Harness::persistent().await;
    let long = "x".repeat(4097);
    for (user, password) in [
        ("admin", "correct horse battery stapler"),
        ("root", PASSWORD),
        ("admin", long.as_str()),
    ] {
        let response = sign_in(&h, user, password, None).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{user}");
        assert!(
            response.headers().get(header::SET_COOKIE).is_none(),
            "{user}"
        );
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
}

#[tokio::test]
async fn sign_in_and_sign_out_from_another_site_are_forbidden() {
    let h = Harness::persistent().await;
    for site in ["cross-site", "same-site"] {
        let response = sign_in(&h, "admin", PASSWORD, Some(site)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{site}");
        assert!(response.headers().get(header::SET_COOKIE).is_none());

        let request = Request::post("/logout")
            .header(header::COOKIE, &h.cookie)
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap();
        let response = h.router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{site}");
    }
}

#[tokio::test]
async fn cross_site_mutation_is_forbidden() {
    let h = Harness::persistent().await;
    let request = Request::post("/api/v2/plan/discard")
        .header(header::COOKIE, &h.cookie)
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    let response = h.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn model_after_import_has_groups_and_routing() {
    let h = Harness::persistent().await;
    let (status, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(model["groups"].as_array().unwrap().len(), 2);
    let destinations = model["destinations"].as_array().unwrap();
    assert_eq!(destinations.len(), 2);
    for (destination, rule) in destinations.iter().zip(["r1", "r2"]) {
        assert!(destination["draft"].is_null());
        assert_eq!(destination["applied"]["exits"], json!(["vpn1"]));
        assert_eq!(
            destination["applied"]["groups"].as_array().unwrap().len(),
            1
        );
        assert_eq!(destination["rule_id"], rule);
        assert_eq!(destination["active_exit"], "vpn1");
    }
    group_id(&model, "All devices");
    let addresses = &model["destinations"][0]["addresses"];
    assert_eq!(
        addresses[0]["value"],
        json!({"Net": {"addr": "198.51.100.0", "prefix": 24}})
    );
    assert_eq!(model["exits"].as_array().unwrap().len(), 2);
    assert_eq!(model["exits"][1]["status"], "Connected");
    assert_eq!(model["networks"][0]["id"], "lan");
    assert_eq!(model["capabilities"]["kill_switch"], true);
    assert_eq!(model["pending"], 0);
    assert_eq!(model["persistent"], true);
}

#[tokio::test]
async fn model_is_503_while_router_unavailable_then_imports() {
    let auth = Auth::new("admin", PASSWORD_HASH, &"k".repeat(32), true).unwrap();
    let driver = FakeDriver::new(router_state());
    driver.fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
    let app = Arc::new(App::new(
        Service::new(driver, FakeFetcher::new(), Store::open(&temp_db()).unwrap()),
        auth,
    ));
    assert!(app.import(NOW).await.is_err());
    let router = unifork::web::router(app.clone());
    let cookie = app.session_cookie();

    let (status, body) = send(&router, Method::GET, "/api/v2/model", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["destinations"].as_array().unwrap().len(), 2);

    app.core().refresh();
    app.core()
        .driver()
        .fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
    let (status, body) = send(&router, Method::GET, "/api/v2/model", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.to_string().contains("timeout"), "{body}");
}

/// P-R12: the scheduler does not wait for a visit to `GET /model` to retry the import.
#[tokio::test]
async fn tick_retries_the_postponed_import() {
    let auth = Auth::new("admin", PASSWORD_HASH, &"k".repeat(32), true).unwrap();
    let driver = FakeDriver::new(router_state());
    driver.fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
    let app = Arc::new(App::new(
        Service::new(driver, FakeFetcher::new(), Store::open(&temp_db()).unwrap()),
        auth,
    ));
    assert!(app.import(NOW).await.is_err());
    let router = unifork::web::router(app.clone());
    let cookie = app.session_cookie();

    app.tick(NOW).await;

    let group = Some(json!({"name": "Новая", "all": true}));
    let (status, body) = send(
        &router,
        Method::POST,
        "/api/v2/groups",
        group,
        Some(&cookie),
    )
    .await;
    assert_ne!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}

/// R21: a change saved before the postponed import would make the store
/// non-empty, and the router's rules would never be imported.
#[tokio::test]
async fn mutations_are_503_until_imported() {
    let auth = Auth::new("admin", PASSWORD_HASH, &"k".repeat(32), true).unwrap();
    let driver = FakeDriver::new(router_state());
    driver.fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
    let app = Arc::new(App::new(
        Service::new(driver, FakeFetcher::new(), Store::open(&temp_db()).unwrap()),
        auth,
    ));
    assert!(app.import(NOW).await.is_err());
    let router = unifork::web::router(app.clone());
    let cookie = app.session_cookie();
    let group = || Some(json!({"name": "Новая", "all": true}));

    let (status, body) = send(
        &router,
        Method::POST,
        "/api/v2/groups",
        group(),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");

    let (status, model) = send(&router, Method::GET, "/api/v2/model", None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{model}");
    assert_eq!(
        model["destinations"].as_array().unwrap().len(),
        2,
        "imported"
    );
    assert_eq!(model["groups"].as_array().unwrap().len(), 2);
    let (status, body) = send(
        &router,
        Method::POST,
        "/api/v2/groups",
        group(),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

/// R21: after a restart the store already has data, so there is nothing to
/// import and no reason to wait for the router before allowing edits.
#[tokio::test]
async fn restart_with_data_and_router_down_is_imported() {
    let path = temp_db();
    drop(Harness::new(Store::open(&path).unwrap()).await);
    let auth = Auth::new("admin", PASSWORD_HASH, &"k".repeat(32), true).unwrap();
    let driver = FakeDriver::new(router_state());
    driver.fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
    let app = Arc::new(App::new(
        Service::new(driver, FakeFetcher::new(), Store::open(&path).unwrap()),
        auth,
    ));

    app.import(NOW).await.unwrap();

    assert!(
        app.state(NOW).await.is_err(),
        "the import did not read the router"
    );
    let router = unifork::web::router(app.clone());
    let (status, body) = send(
        &router,
        Method::POST,
        "/api/v2/groups",
        Some(json!({"name": "Новая", "all": true})),
        Some(&app.session_cookie()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn group_edit_then_plan_then_apply_round_trip() {
    let h = Harness::persistent().await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");

    let (status, body) = h
        .send(
            Method::PUT,
            &format!("/api/v2/groups/{group}"),
            Some(json!({"name": "Офис", "networks": ["lan"], "devices": ["02:00:00:00:00:0A"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 1);
    assert_eq!(model["persistent"], true);

    let (status, plan) = h.send(Method::GET, "/api/v2/plan", None).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    let ids: Vec<&str> = plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["destination:1"], "{plan}");

    let (status, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(
        report["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["result"] == "applied"),
        "{report}"
    );

    let rule = h
        .driver()
        .state()
        .rules
        .into_iter()
        .find(|r| r.id == Some(RuleId("r1".into())))
        .unwrap();
    let Members::Some { devices, .. } = rule.sources else {
        panic!("sources became All");
    };
    assert_eq!(devices.iter().next().unwrap().as_str(), "02:00:00:00:00:0a");

    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 0);
    let (_, plan) = h.send(Method::GET, "/api/v2/plan", None).await;
    assert_eq!(plan, json!({"items": []}));
}

#[tokio::test]
async fn invalid_input_is_422() {
    let h = Harness::persistent().await;
    for body in [
        json!({"name": " ", "all": true}),
        json!({"name": "Пусто"}),
        json!({"name": "Плохой MAC", "devices": ["02:00:00:zz:00:01"]}),
    ] {
        let (status, _) = h.send(Method::POST, "/api/v2/groups", Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/destinations",
            Some(json!({
                "name": "Сеть",
                "kind": "Addresses",
                "ports": "443",
                "addresses": [{"value": "192.0.2.300", "comment": ""}],
            })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body) = h
        .routing(1, json!({"groups": [1], "exits": ["wan1", "vpn1"]}))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
}

#[tokio::test]
async fn new_routing_is_planned_and_discard_drops_drafts() {
    let h = Harness::persistent().await;
    let (status, created) = h
        .send(
            Method::POST,
            "/api/v2/destinations",
            Some(json!({
                "name": "Тест",
                "kind": "Addresses",
                "ports": "443, 8000-8010",
                "addresses": [{"value": "192.0.2.10", "comment": "сервер"}],
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let destination = created["id"].as_i64().unwrap();
    let (status, body) = h
        .routing(destination, json!({"groups": [1], "exits": ["wan1"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], destination);

    assert_eq!(h.plan_ids().await, [format!("destination:{destination}")]);
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 1);

    let (status, _) = h.send(Method::POST, "/api/v2/plan/discard", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 0);
    assert_eq!(model["destinations"].as_array().unwrap().len(), 2);
    assert_eq!(h.driver().state().rules.len(), 2);
}

/// M11: reverting an Upsert draft of a group restores its applied value and
/// journals the line.
#[tokio::test]
async fn revert_group_upsert() {
    let h = Harness::persistent().await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");

    let (status, body) = h
        .send(
            Method::PUT,
            &format!("/api/v2/groups/{group}"),
            Some(json!({"name": "Офис", "all": true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 1);

    let (status, body) = h
        .send(
            Method::POST,
            &format!("/api/v2/groups/{group}/revert"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 0);
    let stored = model["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["applied"]["id"] == group)
        .unwrap();
    assert_eq!(stored["draft"], Value::Null);
    assert_eq!(stored["applied"]["name"], "Group 1");

    let (status, events) = h
        .send(
            Method::GET,
            &format!("/api/v2/events?object=group:{group}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{events}");
    let event = &events["events"].as_array().unwrap()[0];
    assert_eq!(event["kind"], "revert");
    // The line names the object as the user sees it: the draft's name.
    assert_eq!(event["text"], "Changes to \"Офис\" reverted");
}

/// M11: reverting a Delete draft of a destination un-marks it.
#[tokio::test]
async fn revert_destination_delete() {
    let h = Harness::persistent().await;
    let (status, _) = h.send(Method::DELETE, "/api/v2/destinations/1", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 1);

    let (status, body) = h
        .send(Method::POST, "/api/v2/destinations/1/revert", None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 0);
    let entry = model["destinations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["applied"]["id"] == 1)
        .unwrap();
    assert_eq!(entry["draft"], Value::Null);
    assert_eq!(h.plan_ids().await, Vec::<String>::new());
}

/// M11: reverting the creation of a never-applied destination removes its row.
#[tokio::test]
async fn revert_never_applied_destination_removes_it() {
    let h = Harness::persistent().await;
    let id = h
        .create_destination(json!({
            "name": "Временное",
            "kind": "Addresses",
            "addresses": [{"value": "192.0.2.50", "comment": ""}],
        }))
        .await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 1);

    let (status, body) = h
        .send(
            Method::POST,
            &format!("/api/v2/destinations/{id}/revert"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 0);
    assert!(
        !model["destinations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["draft"]["Upsert"]["id"] == id || d["applied"]["id"] == id),
        "{model}"
    );
}

/// M11: reverting the creation of a never-applied group a destination draft
/// still uses is refused with the same `in_use` code as a delete.
#[tokio::test]
async fn revert_never_applied_group_refused_while_in_use() {
    let h = Harness::persistent().await;
    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/groups",
            Some(json!({"name": "Новая", "networks": ["lan"]})),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let group = body["id"].as_i64().unwrap();
    let (status, body) = h
        .routing(1, json!({"groups": [group], "exits": ["vpn1"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = h
        .send(
            Method::POST,
            &format!("/api/v2/groups/{group}/revert"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "in_use", "{body}");
    assert_eq!(body["destinations"], json!([1]), "{body}");

    // The group's draft is untouched.
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 2);
}

#[tokio::test]
async fn revert_unknown_id_is_404() {
    let h = Harness::persistent().await;
    for uri in ["/api/v2/groups/99/revert", "/api/v2/destinations/99/revert"] {
        let (status, _) = h.send(Method::POST, uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
}

/// Review Focus 3: routing changed and changed back is no change at all.
#[tokio::test]
async fn routing_back_to_applied_leaves_no_item() {
    let h = Harness::persistent().await;
    let (status, body) = h
        .routing(1, json!({"groups": [1], "exits": ["wan1"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(h.plan_ids().await, ["destination:1"]);

    let (status, body) = h
        .routing(1, json!({"groups": [1], "exits": ["vpn1"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    assert!(h.plan_ids().await.is_empty());
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 0);
}

/// Review Focus 4: two router rules on the same sources become two
/// destinations sharing one group, each linked to its rule.
#[tokio::test]
async fn fresh_store_imports_routing() {
    let lan = || Members::some([NetworkId("lan".into())], []).unwrap();
    let target = |address: &str| RuleTarget::Addresses {
        values: vec![AddressValue::parse(address).unwrap()],
        ports: Ports::default(),
    };
    let mut state = router_state();
    state.rules = vec![
        rule("r1", "Work", lan(), target("198.51.100.0/24")),
        rule("r2", "Mail", lan(), target("203.0.113.0/24")),
    ];
    state.rules[1].kill_switch = true;
    let h = Harness::with_router(Store::open(&temp_db()).unwrap(), FakeFetcher::new(), state).await;

    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;

    let groups = model["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{model}");
    let group = &groups[0]["applied"]["id"];
    let destinations = model["destinations"].as_array().unwrap();
    assert_eq!(destinations.len(), 2, "{model}");
    for (destination, rule) in destinations.iter().zip(["r1", "r2"]) {
        assert_eq!(destination["applied"]["groups"], json!([group]));
        assert_eq!(destination["applied"]["exits"], json!(["vpn1"]));
        assert_eq!(destination["rule_id"], rule);
        assert_eq!(destination["active_exit"], "vpn1");
    }
    assert_eq!(destinations[1]["applied"]["kill_switch"], true);
    assert_eq!(model["pending"], 0);
    assert!(h.plan_ids().await.is_empty());
}

#[tokio::test]
async fn routing_rejects_wan_with_another_exit() {
    let mut state = router_state();
    let lan = Members::some([NetworkId("lan".into())], []).unwrap();
    let region = RuleTarget::Unsupported {
        summary: "region".into(),
    };
    state.rules.push(rule("r3", "Region", lan, region));
    let h = Harness::with_router(Store::open(&temp_db()).unwrap(), FakeFetcher::new(), state).await;
    let (status, text) = h.routing(3, json!({"groups": [], "exits": []})).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "read-only: {text}"
    );
    for body in [
        json!({"groups": [1], "exits": ["wan1", "vpn1"]}),
        json!({"groups": [1], "exits": ["vpn1", "vpn1"]}),
        json!({"groups": [1], "exits": ["missing"]}),
        json!({"groups": [99], "exits": ["vpn1"]}),
    ] {
        let (status, text) = h.routing(1, body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body} {text}");
    }
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 0, "no draft");
    let (status, _) = h
        .routing(99, json!({"groups": [1], "exits": ["vpn1"]}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
/// Kill Switch is the user's choice with several exits too: without it,
/// traffic takes the WAN until UniFork switches and when every exit is down.
async fn routing_keeps_kill_switch_off_with_two_exits() {
    let mut state = router_state();
    let mut spare = state.exits[1].clone();
    spare.id = ExitId("vpn2".into());
    spare.name = "Spare".into();
    state.exits.push(spare);
    let store = Store::open(&temp_db()).unwrap();
    let h = Harness::with_router(store, FakeFetcher::new(), state).await;
    let spare = "vpn2";
    let (status, body) = h
        .routing(
            1,
            json!({"groups": [1], "exits": [spare, "vpn1"], "kill_switch": false}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let draft = &h.destination_entry(1).await["draft"]["Upsert"];
    assert_eq!(draft["kill_switch"], false, "{draft}");
    assert_eq!(draft["exits"], json!([spare, "vpn1"]));
    assert_eq!(draft["enabled"], true);
    assert_eq!(draft["name"], "Work", "the rest of the destination stays");
}

/// R19: the group edit reached r1 but not the new destination; discarding it
/// would leave the router ahead of the model.
#[tokio::test]
async fn discard_after_partial_apply_is_conflict() {
    let h = Harness::persistent().await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");
    let (status, body) = h
        .send(
            Method::PUT,
            &format!("/api/v2/groups/{group}"),
            Some(
                json!({"name": "Группа 1", "networks": ["lan"], "devices": ["02:00:00:00:00:0A"]}),
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, created) = h
        .send(
            Method::POST,
            "/api/v2/destinations",
            Some(json!({
                "name": "Тест",
                "kind": "Addresses",
                "addresses": [{"value": "192.0.2.10"}],
            })),
        )
        .await;
    let created = created["id"].as_i64().unwrap();
    let (status, body) = h
        .routing(created, json!({"groups": [group], "exits": ["vpn1"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(h.plan_ids().await.len(), 2);
    h.driver()
        .fail_next(FakeOp::Create, DriverError::Unavailable("timeout".into()));
    let (status, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(
        report["items"][0],
        json!({"id": "destination:1", "result": "applied", "reason": null, "codes": []}),
        "{report}"
    );

    let (status, body) = h.send(Method::POST, "/api/v2/plan/discard", None).await;

    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["destinations"], json!([1]), "{body}");
    assert_eq!(body["code"], "diverged", "{body}");
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["pending"], 2, "group and destination drafts stay");
}

/// M5: a group goes only once no destination uses it, applied or in a draft.
#[tokio::test]
async fn delete_group_refused_while_a_destination_uses_it() {
    let h = Harness::persistent().await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");
    let uri = format!("/api/v2/groups/{group}");
    let (status, body) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["destinations"], json!([1]));
    assert_eq!(body["code"], "in_use");

    // The draft drops the group, the applied value still has it.
    let (status, body) = h.routing(1, json!({"groups": [], "exits": ["vpn1"]})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["destinations"], json!([1]));

    h.plan_ids().await;
    let (status, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": ["destination:1"]})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["items"][0]["result"], "applied", "{report}");
    let (status, _) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = h.send(Method::DELETE, "/api/v2/groups/99", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// M5: a group only an Upsert draft of a destination uses is still in use.
#[tokio::test]
async fn delete_group_refused_when_only_a_draft_uses_it() {
    let h = Harness::persistent().await;
    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/groups",
            Some(json!({"name": "Новая", "networks": ["lan"]})),
        )
        .await;
    assert!(status.is_success(), "{body}");
    let group = body["id"].as_i64().unwrap();
    let (status, body) = h
        .routing(1, json!({"groups": [group], "exits": ["vpn1"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let uri = format!("/api/v2/groups/{group}");
    let (status, body) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "in_use", "{body}");
    assert_eq!(body["destinations"], json!([1]), "{body}");
}

#[tokio::test]
async fn conflict_bodies_carry_a_code() {
    let h = Harness::persistent().await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");
    let (status, body) = h
        .send(Method::DELETE, &format!("/api/v2/groups/{group}"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "in_use", "{body}");
    assert_eq!(body["error"], "used by destinations", "{body}");
    assert_eq!(body["destinations"], json!([1]), "{body}");
}

#[tokio::test]
async fn mutations_without_persistent_store_are_503() {
    let h = Harness::new(Store::open_memory()).await;
    let (status, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(model["persistent"], false);
    assert_eq!(model["destinations"].as_array().unwrap().len(), 2);

    for (method, uri, body) in [
        (
            Method::POST,
            "/api/v2/groups",
            Some(json!({"name": "Новая", "all": true})),
        ),
        (Method::DELETE, "/api/v2/destinations/1", None),
        (
            Method::PUT,
            "/api/v2/destinations/1/routing",
            Some(json!({"groups": [], "exits": []})),
        ),
        (
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        ),
        (Method::POST, "/api/v2/plan/discard", None),
        (
            Method::PUT,
            "/api/v2/exits/vpn1/label",
            Some(json!({"label": "Туннель"})),
        ),
    ] {
        let (status, body) = h.send(method, uri, body).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{uri}");
        assert_eq!(body, "storage not configured");
    }
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["groups"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn exit_toggle_is_immediate() {
    let h = Harness::persistent().await;
    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/exits/vpn1/enabled",
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(!h.driver().state().exits[1].enabled);
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["exits"][1]["enabled"], false);
    assert_eq!(model["pending"], 0);
    let (_, plan) = h.send(Method::GET, "/api/v2/plan", None).await;
    assert_eq!(plan, json!({"items": []}));
}

#[tokio::test]
async fn empty_label_clears_it() {
    let h = Harness::persistent().await;
    let uri = "/api/v2/exits/vpn1/label";
    let (status, body) = h
        .send(Method::PUT, uri, Some(json!({"label": "Туннель"})))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["exits"][1]["label"], "Туннель");

    let (status, body) = h.send(Method::PUT, uri, Some(json!({"label": ""}))).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, cleared) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_ne!(cleared["exits"][1]["label"], "Туннель", "{cleared}");

    h.send(Method::PUT, uri, Some(json!({"label": "Снова"})))
        .await;
    let (status, _) = h
        .send(Method::PUT, uri, Some(json!({"label": "   "})))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, blank) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(blank["exits"][1]["label"], cleared["exits"][1]["label"]);

    let (status, _) = h
        .send(
            Method::PUT,
            "/api/v2/exits/missing/label",
            Some(json!({"label": ""})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn exit_label_saves_immediately() {
    let h = Harness::persistent().await;
    let (status, body) = h
        .send(
            Method::PUT,
            "/api/v2/exits/vpn1/label",
            Some(json!({"label": " Туннель "})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["exits"][1]["label"], "Туннель");
    assert_eq!(model["pending"], 0);
    let (status, _) = h
        .send(
            Method::PUT,
            "/api/v2/exits/missing/label",
            Some(json!({"label": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

const LIST_URL: &str = "https://lists.example.com/blocklist.txt";

fn domains_body(name: &str, domains: &[&str]) -> Value {
    json!({"name": name, "kind": "Domains", "domains": domains})
}

fn answer(h: &Harness, domain: &str, ips: &[&str]) {
    let ips = ips.iter().map(|ip| ip.parse().unwrap()).collect();
    h.fetcher().set_lookup(domain, Ok((ips, 600)));
}

#[tokio::test]
async fn preview_reports_dropped_lines() {
    let fetcher = FakeFetcher::new();
    fetcher.set_list(
        LIST_URL,
        Ok("# comment\n203.0.113.7\nthis is not a list line\n10.0.0.5\nads.example.com\n".into()),
    );
    fetcher.set_lookup(
        "ads.example.com",
        Ok((vec!["203.0.113.9".parse().unwrap()], 600)),
    );
    let h = Harness::with_fetcher(Store::open(&temp_db()).unwrap(), fetcher).await;

    let (status, preview) = h
        .send(
            Method::POST,
            "/api/v2/destinations/preview",
            Some(json!({"name": "Список", "kind": "List", "list_url": LIST_URL})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let found: Vec<String> = preview["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["value"]["Net"]["addr"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(found, ["203.0.113.7", "203.0.113.9"], "{preview}");
    let dropped: Vec<(&str, &str)> = preview["dropped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["value"].as_str().unwrap(), d["reason"].as_str().unwrap()))
        .collect();
    assert!(
        dropped.contains(&("this is not a list line", "Unparsable")),
        "{preview}"
    );
    assert!(dropped.contains(&("10.0.0.5/32", "Private")), "{preview}");

    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(model["destinations"].as_array().unwrap().len(), 2);
    assert_eq!(model["pending"], 0);
}

#[tokio::test]
async fn domains_destination_resolves_and_shows_freshness() {
    let h = Harness::persistent().await;
    // The save fetches at once; a failure stays in the freshness, not the save.
    let id = h
        .create_destination(domains_body("Сайт", &["A.Example.com."]))
        .await;
    let freshness = &h.destination_entry(id).await["freshness"];
    assert!(freshness["last_error"].is_string(), "{freshness}");
    assert!(h.versions(id).await.is_empty());

    answer(&h, "a.example.com", &["203.0.113.5"]);
    let (status, outcome) = h
        .send(
            Method::POST,
            &format!("/api/v2/destinations/{id}/refresh"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{outcome}");
    assert_eq!(outcome["outcome"], "new_current", "{outcome}");
    assert!(outcome["version"].is_i64(), "{outcome}");
    assert_eq!(outcome["sync"], json!([]), "{outcome}");

    let freshness = &h.destination_entry(id).await["freshness"];
    assert!(freshness["last_success"].is_i64(), "{freshness}");
    assert_eq!(freshness["stale"], false);
    assert_eq!(freshness["held"], false);
    assert!(freshness["last_error"].is_null());
    assert_eq!(freshness["domain_moved"], json!([]));

    let versions = h.versions(id).await;
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0]["status"], "Current");
    assert_eq!(versions[0]["count"], 1);
    assert_eq!(versions[0]["added"], 1);
    assert_eq!(versions[0]["removed"], 0);
    assert!(versions[0].get("entries").is_none());
}

#[tokio::test]
async fn saved_domains_draft_is_resolved_before_the_plan_is_read() {
    let h = Harness::persistent().await;
    answer(&h, "a.example.com", &["203.0.113.5"]);
    let id = h
        .create_destination(domains_body("Сайт", &["a.example.com"]))
        .await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");
    let (status, body) = h
        .routing(id, json!({"groups": [group], "exits": ["vpn1"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, plan) = h.send(Method::GET, "/api/v2/plan", None).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    let item = plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == format!("destination:{id}"))
        .unwrap_or_else(|| panic!("{plan}"));
    assert_eq!(item["blocked_codes"], json!([]), "{plan}");
}

#[tokio::test]
async fn held_version_accept_writes_rule() {
    let h = Harness::persistent().await;
    let all = [
        "203.0.113.1",
        "203.0.113.10",
        "203.0.113.20",
        "203.0.113.30",
    ];
    answer(&h, "a.example.com", &all);
    let dest = h
        .create_destination(domains_body("Сайт", &["a.example.com"]))
        .await;
    h.send(
        Method::POST,
        &format!("/api/v2/destinations/{dest}/refresh"),
        None,
    )
    .await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");
    let (status, body) = h
        .routing(dest, json!({"groups": [group], "exits": ["vpn1"]}))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");

    answer(&h, "a.example.com", &["203.0.113.1"]);
    let (_, outcome) = h
        .send(
            Method::POST,
            &format!("/api/v2/destinations/{dest}/refresh"),
            None,
        )
        .await;
    assert_eq!(outcome["outcome"], "held", "{outcome}");
    assert!(outcome["reason"].is_string(), "{outcome}");
    assert_eq!(
        outcome["codes"],
        json!([{"code": "held_sharp_change", "params": {"before": "4", "after": "1"}}]),
        "{outcome}"
    );
    let held = outcome["version"]
        .as_i64()
        .unwrap_or_else(|| panic!("{outcome}"));
    assert_eq!(h.destination_entry(dest).await["freshness"]["held"], true);
    let versions = h.versions(dest).await;
    assert_eq!(versions[0]["id"], held);
    assert!(versions[0]["status"]["Held"].is_string(), "{versions:?}");
    assert_eq!(versions[0]["removed"], 3);

    let (status, detail) = h
        .send(
            Method::GET,
            &format!("/api/v2/destinations/{dest}/versions/{held}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["entries"].as_array().unwrap().len(), 1);
    assert_eq!(detail["removed"].as_array().unwrap().len(), 3);
    assert_eq!(detail["added"], json!([]));

    let (status, report) = h
        .send(
            Method::POST,
            &format!("/api/v2/destinations/{dest}/versions/{held}/accept"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["items"][0]["result"], "applied", "{report}");
    assert_eq!(h.destination_entry(dest).await["freshness"]["held"], false);
    assert_eq!(h.versions(dest).await[0]["status"], "Current");
    let written = h
        .driver()
        .state()
        .rules
        .into_iter()
        .filter(|r| r.name == "Сайт")
        .collect::<Vec<_>>();
    assert_eq!(written.len(), 1);
    let RuleTarget::Addresses { values, .. } = &written[0].target else {
        panic!("not an address rule");
    };
    assert_eq!(values, &[AddressValue::parse("203.0.113.1").unwrap()]);
}

#[tokio::test]
async fn versions_list_only_the_effective_config() {
    let h = Harness::persistent().await;
    answer(&h, "a.example.com", &["203.0.113.5"]);
    answer(&h, "b.example.com", &["203.0.113.6"]);
    let dest = h
        .create_destination(domains_body("Сайт", &["a.example.com"]))
        .await;
    let old = h.versions(dest).await[0]["id"].as_i64().unwrap();

    // A new source config: the save fetches its first version, and only that
    // one is listed.
    let (status, _) = h
        .send(
            Method::PUT,
            &format!("/api/v2/destinations/{dest}"),
            Some(domains_body("Сайт", &["b.example.com"])),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let versions = h.versions(dest).await;
    assert_eq!(versions.len(), 1, "{versions:?}");
    assert_ne!(versions[0]["id"], old);
    assert_eq!(versions[0]["status"], "Current");
    assert_eq!(versions[0]["count"], 1);
    assert_eq!(versions[0]["added"], 1);

    // The old version stays stored and readable; it still cannot become current.
    let (status, _) = h
        .send(
            Method::GET,
            &format!("/api/v2/destinations/{dest}/versions/{old}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = h
        .send(
            Method::POST,
            &format!("/api/v2/destinations/{dest}/versions/{old}/accept"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    // Back to the first config: its versions are listed again.
    h.send(
        Method::PUT,
        &format!("/api/v2/destinations/{dest}"),
        Some(domains_body("Сайт", &["a.example.com"])),
    )
    .await;
    let versions = h.versions(dest).await;
    assert_eq!(versions.len(), 1, "{versions:?}");
    assert_eq!(versions[0]["id"], old);
}

#[tokio::test]
async fn versions_of_a_destination_marked_for_deletion_are_empty() {
    let h = Harness::persistent().await;
    answer(&h, "a.example.com", &["203.0.113.5"]);
    let dest = h
        .create_destination(domains_body("Сайт", &["a.example.com"]))
        .await;
    h.send(
        Method::POST,
        &format!("/api/v2/destinations/{dest}/refresh"),
        None,
    )
    .await;
    let (status, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(h.versions(dest).await.len(), 1);

    let (status, body) = h
        .send(
            Method::DELETE,
            &format!("/api/v2/destinations/{dest}"),
            None,
        )
        .await;
    assert!(status.is_success(), "{status} {body}");
    assert_eq!(h.destination_entry(dest).await["draft"], "Delete");
    assert_eq!(h.versions(dest).await, Vec::<Value>::new());

    let (status, _) = h
        .send(Method::GET, "/api/v2/destinations/999/versions", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn accept_other_config_is_409() {
    let h = Harness::persistent().await;
    answer(&h, "a.example.com", &["203.0.113.5"]);
    let dest = h
        .create_destination(domains_body("Сайт", &["a.example.com"]))
        .await;
    let other = h
        .create_destination(domains_body("Другой", &["a.example.com"]))
        .await;
    h.send(
        Method::POST,
        &format!("/api/v2/destinations/{dest}/refresh"),
        None,
    )
    .await;
    let old = h.versions(dest).await[0]["id"].as_i64().unwrap();

    let (status, _) = h
        .send(
            Method::PUT,
            &format!("/api/v2/destinations/{dest}"),
            Some(domains_body("Сайт", &["b.example.com"])),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = h
        .send(
            Method::POST,
            &format!("/api/v2/destinations/{dest}/versions/{old}/accept"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let (status, _) = h
        .send(
            Method::POST,
            &format!("/api/v2/destinations/{other}/versions/{old}/accept"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = h
        .send(
            Method::GET,
            &format!("/api/v2/destinations/{other}/versions/{old}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn invalid_list_url_is_400() {
    let h = Harness::persistent().await;
    for url in [
        "http://lists.example.com/a.txt",
        "https://127.0.0.1/a.txt",
        "https://lists.example.com:8443/a.txt",
        "not a url",
    ] {
        let body = json!({"name": "Список", "kind": "List", "list_url": url});
        for uri in ["/api/v2/destinations", "/api/v2/destinations/preview"] {
            let (status, text) = h.send(Method::POST, uri, Some(body.clone())).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{url} {uri} {text}");
        }
    }
}

#[tokio::test]
async fn source_limits_are_422() {
    let h = Harness::persistent().await;
    let many: Vec<String> = (0..101).map(|i| format!("h{i}.example.com")).collect();
    let resolvers: Vec<String> = (1..=6).map(|i| format!("192.0.2.{i}")).collect();
    for body in [
        json!({"name": "Много", "kind": "Domains", "domains": many}),
        json!({"name": "Резолверы", "kind": "Domains", "domains": ["a.example.com"], "resolvers": resolvers}),
        json!({"name": "Домен", "kind": "Domains", "domains": ["no_dot"]}),
        json!({"name": "Адрес", "kind": "Addresses", "addresses": [{"value": "192.0.2.1", "watch_domain": "bad domain"}]}),
        json!({"name": "Не там", "kind": "Domains", "domains": ["a.example.com"], "addresses": [{"value": "192.0.2.1", "watch_domain": "a.example.com"}]}),
    ] {
        let (status, text) = h
            .send(Method::POST, "/api/v2/destinations", Some(body.clone()))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body} {text}");
    }
}

#[tokio::test]
async fn source_limits_take_exactly_the_most_allowed() {
    let h = Harness::persistent().await;
    let domains: Vec<String> = (0..100).map(|i| format!("h{i}.example.com")).collect();
    let resolvers: Vec<String> = (1..=5).map(|i| format!("192.0.2.{i}")).collect();
    for body in [
        json!({"name": "Сто", "kind": "Domains", "domains": domains}),
        json!({"name": "Пять", "kind": "Domains", "domains": ["a.example.com"], "resolvers": resolvers}),
    ] {
        let (status, text) = h
            .send(Method::POST, "/api/v2/destinations", Some(body.clone()))
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body} {text}");
    }
}

/// Imported UniFi domain rules may hold up to 1000 domains; only the dynamic kinds are capped.
#[tokio::test]
async fn router_domains_keep_more_than_a_hundred() {
    let h = Harness::persistent().await;
    let many: Vec<String> = (0..101).map(|i| format!("h{i}.example.com")).collect();

    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/destinations",
            Some(json!({"name": "Импорт", "kind": "RouterDomains", "domains": many})),
        )
        .await;

    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn internal_domain_is_kept_only_when_marked() {
    let h = Harness::persistent().await;
    answer(&h, "intra.example.com", &["10.20.30.40"]);
    for (internal, kept) in [(false, 0), (true, 1)] {
        let (status, preview) = h
            .send(
                Method::POST,
                "/api/v2/destinations/preview",
                Some(json!({
                    "name": "Внутренний", "kind": "Domains",
                    "domains": ["intra.example.com"], "internal": internal,
                })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{preview}");
        assert_eq!(
            preview["entries"].as_array().unwrap().len(),
            kept,
            "{preview}"
        );
    }
}

#[tokio::test]
async fn manual_address_refresh_uses_the_scheduled_sync_even_before_due() {
    const PATH: &str = "/api/v2/settings/refresh/status";
    let h = Harness::persistent().await;
    for method in [Method::GET, Method::POST] {
        let (status, _) = send(&h.router, method, PATH, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (_, summary) = h.send(Method::GET, PATH, None).await;
    assert_eq!(
        summary,
        json!({"last_success": null, "next_due": null, "errors": {}})
    );

    answer(&h, "a.example.com", &["203.0.113.1"]);
    let id = h
        .create_destination(domains_body("Refresh test", &["a.example.com"]))
        .await;
    let (status, summary) = h.send(Method::POST, PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    let last = summary["last_success"].as_i64().unwrap();
    assert!(summary["next_due"].as_i64().unwrap() > last);

    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");
    assert_eq!(
        h.routing(id, json!({"groups": [group], "exits": ["vpn1"]}))
            .await
            .0,
        StatusCode::OK
    );
    let (status, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");

    answer(&h, "a.example.com", &["203.0.113.2"]);
    let scheduled = h.app.core().refresh_due(last).await.unwrap();
    assert!(scheduled.refreshed.is_empty());
    let (status, summary) = h.send(Method::POST, PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert_eq!(summary["errors"], json!({}));
    let rule = h
        .driver()
        .state()
        .rules
        .into_iter()
        .find(|r| r.name == "Refresh test")
        .unwrap();
    let RuleTarget::Addresses { values, .. } = rule.target else {
        panic!("expected an address rule");
    };
    assert_eq!(values, [AddressValue::parse("203.0.113.2").unwrap()]);

    let failed = h
        .create_destination(domains_body("Missing answer", &["missing.example.com"]))
        .await;
    let (status, summary) = h.send(Method::POST, PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{summary}");
    assert!(
        summary["errors"][failed.to_string()]
            .as_str()
            .unwrap()
            .contains("missing.example.com")
    );
    let (_, loaded) = h.send(Method::GET, PATH, None).await;
    assert_eq!(loaded["errors"], summary["errors"]);
}

#[tokio::test]
async fn settings_round_trip_and_validation() {
    let h = Harness::persistent().await;
    let (status, settings) = h.send(Method::GET, "/api/v2/settings/refresh", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings["list_minutes"], 60);

    let mut changed = settings.clone();
    changed["list_minutes"] = json!(30);
    let (status, body) = h
        .send(
            Method::PUT,
            "/api/v2/settings/refresh",
            Some(changed.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, settings) = h.send(Method::GET, "/api/v2/settings/refresh", None).await;
    assert_eq!(settings, changed);

    let mut bad = changed.clone();
    bad["ttl_min"] = json!(10);
    let (status, _) = h
        .send(Method::PUT, "/api/v2/settings/refresh", Some(bad))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut bad = changed.clone();
    bad["resolvers"] = json!([
        "192.0.2.1",
        "192.0.2.2",
        "192.0.2.3",
        "192.0.2.4",
        "192.0.2.5",
        "192.0.2.6"
    ]);
    let (status, _) = h
        .send(Method::PUT, "/api/v2/settings/refresh", Some(bad))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, settings) = h.send(Method::GET, "/api/v2/settings/refresh", None).await;
    assert_eq!(settings, changed);
}

/// A new one-address destination routed from group 1 through WAN; returns its id.
async fn draft_routing(h: &Harness, kill_switch: bool) -> i64 {
    let destination = h
        .create_destination(json!({
            "name": "Тест",
            "kind": "Addresses",
            "addresses": [{"value": "192.0.2.10", "comment": "сервер"}],
        }))
        .await;
    let (status, body) = h
        .routing(
            destination,
            json!({"groups": [1], "exits": ["wan1"], "kill_switch": kill_switch}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    destination
}

#[tokio::test]
async fn plan_view_shape() {
    let h = Harness::persistent().await;
    let destination = draft_routing(&h, true).await;
    let (status, _) = h
        .send(
            Method::POST,
            "/api/v2/groups",
            Some(json!({"name": "Новая", "all": true})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, plan) = h.send(Method::GET, "/api/v2/plan", None).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    let items = plan["items"].as_array().unwrap();
    let item = items
        .iter()
        .find(|i| i["id"] == format!("destination:{destination}"))
        .unwrap_or_else(|| panic!("{plan}"));
    assert_eq!(item["action"], "create");
    assert_eq!(item["writes_router"], true);
    assert_eq!(item["addresses"], 1);
    assert_eq!(item["kill_switch"], true);
    assert_eq!(item["destinations"], json!([destination]));
    assert_eq!(item["needs_confirmation"], false);
    assert!(item["blocked"].is_null(), "{item}");
    assert!(item["title"].is_string());
    assert_eq!(item["rule_name"], "Тест", "{item}");
    assert_eq!(item["recreate"], false);
    let local = items
        .iter()
        .find(|i| i["action"] == "local")
        .unwrap_or_else(|| panic!("{plan}"));
    assert_eq!(local["writes_router"], false);
    assert!(local["rule_name"].is_null(), "{local}");
    assert_eq!(local["recreate"], false);
    assert!(local["addresses"].is_null());
    assert!(local["kill_switch"].is_null());
}

#[tokio::test]
async fn delete_item_carries_the_destination_kill_switch() {
    let h = Harness::persistent().await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let destination = model["destinations"][0]["applied"]["id"].as_i64().unwrap();
    let kill_switch = model["destinations"][0]["applied"]["kill_switch"].clone();
    let uri = format!("/api/v2/destinations/{destination}");
    let (status, body) = h.send(Method::DELETE, &uri, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (_, plan) = h.send(Method::GET, "/api/v2/plan", None).await;
    let item = plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["action"] == "delete")
        .unwrap_or_else(|| panic!("{plan}"));
    assert_eq!(item["writes_router"], true);
    assert_eq!(item["needs_confirmation"], true);
    assert!(item["addresses"].is_null());
    assert_eq!(item["kill_switch"], kill_switch);
}

#[tokio::test]
async fn apply_view_shape() {
    let h = Harness::persistent().await;
    let destination = draft_routing(&h, false).await;
    let (status, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    let item = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == format!("destination:{destination}"))
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(item["result"], "applied");
    assert!(item["reason"].is_null(), "{item}");
    assert_eq!(item["codes"], json!([]), "{item}");
}

#[tokio::test]
async fn blocked_and_skipped_items_carry_codes() {
    let h = Harness::persistent().await;
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let destination = model["destinations"][0]["applied"]["id"].as_i64().unwrap();
    let uri = format!("/api/v2/destinations/{destination}");
    h.send(Method::DELETE, &uri, None).await;
    let id = format!("destination:{destination}");
    let confirm = json!([{"code": "needs_confirmation", "params": {}}]);

    let (_, plan) = h.send(Method::GET, "/api/v2/plan", None).await;
    let item = plan["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id)
        .unwrap_or_else(|| panic!("{plan}"));
    assert_eq!(item["blocked_codes"], confirm, "{item}");
    assert_eq!(item["blocked"], "awaiting confirmation of the delete");

    let (_, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    let item = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == id)
        .unwrap_or_else(|| panic!("{report}"));
    assert_eq!(item["result"], "skipped");
    assert_eq!(item["codes"], confirm, "{item}");
    assert_eq!(item["reason"], "awaiting confirmation of the delete");
}

#[tokio::test]
async fn failed_apply_item_has_a_reason() {
    let h = Harness::persistent().await;
    draft_routing(&h, false).await;
    h.driver()
        .fail_next(FakeOp::Create, DriverError::Rejected("нет места".into()));
    let (_, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    let failed = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["result"] == "failed")
        .unwrap_or_else(|| panic!("{report}"));
    assert!(failed["reason"].as_str().is_some_and(|r| !r.is_empty()));
}

#[tokio::test]
async fn refresh_of_a_static_destination_is_not_dynamic() {
    let h = Harness::persistent().await;
    let dest = h
        .create_destination(json!({
            "name": "Тест",
            "kind": "Addresses",
            "addresses": [{"value": "192.0.2.10"}],
        }))
        .await;
    let (status, outcome) = h
        .send(
            Method::POST,
            &format!("/api/v2/destinations/{dest}/refresh"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{outcome}");
    assert_eq!(
        outcome,
        json!({"outcome": "not_dynamic", "version": null, "reason": null, "codes": [], "sync": null})
    );
}

#[tokio::test]
async fn exit_toggle_works_without_storage() {
    let h = Harness::new(Store::open_memory()).await;
    let (status, body) = h
        .send(
            Method::POST,
            "/api/v2/exits/vpn1/enabled",
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(!h.driver().state().exits[1].enabled);
}

#[tokio::test]
async fn early_errors_are_no_store() {
    let h = Harness::new(Store::open_memory()).await;
    let no_session = Request::get("/api/v2/model").body(Body::empty()).unwrap();
    let cross_site = Request::post("/api/v2/plan/discard")
        .header(header::COOKIE, &h.cookie)
        .header("sec-fetch-site", "cross-site")
        .body(Body::empty())
        .unwrap();
    let no_storage = Request::post("/api/v2/plan/discard")
        .header(header::COOKIE, &h.cookie)
        .body(Body::empty())
        .unwrap();
    for (request, expected) in [
        (no_session, StatusCode::UNAUTHORIZED),
        (cross_site, StatusCode::FORBIDDEN),
        (no_storage, StatusCode::SERVICE_UNAVAILABLE),
    ] {
        let (status, cache) = cache_control(&h, request).await;
        assert_eq!(status, expected);
        assert_eq!(cache.as_deref(), Some("no-store"), "{expected}");
    }
}

#[tokio::test]
async fn index_with_session_serves_built_or_placeholder() {
    let h = Harness::persistent().await;
    let request = Request::get("/").body(Body::empty()).unwrap();
    let response = h.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER, "needs a session");
    assert_eq!(response.headers()[header::LOCATION], "/login");

    let (status, body) = h.send(Method::GET, "/", None).await;
    assert_eq!(status, StatusCode::OK);
    let page = body.as_str().unwrap();
    let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/dist/index.html");
    if built.exists() {
        assert_eq!(page, std::fs::read_to_string(built).unwrap());
    } else {
        assert!(page.contains("not built into this binary"), "{page}");
    }
}

#[tokio::test]
async fn ui_index_is_not_cached_immutably() {
    let _turn = UI_DIST.lock().await;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/dist");
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    let id = std::process::id();
    let outside = format!("test-{id}.json");
    let inside = format!("test-{id}.js");
    std::fs::write(dir.join(&outside), "{}").unwrap();
    std::fs::write(dir.join("assets").join(&inside), "export {}").unwrap();
    let h = Harness::persistent().await;
    let mut cache = Vec::new();
    for uri in [
        "/ui/index.html".to_owned(),
        format!("/ui/{outside}"),
        format!("/ui/assets/{inside}"),
    ] {
        let request = Request::get(&uri).body(Body::empty()).unwrap();
        let response = h.router.clone().oneshot(request).await.unwrap();
        let value = response
            .headers()
            .get(header::CACHE_CONTROL)
            .map(|v| v.to_str().unwrap().to_owned());
        cache.push((uri, response.status(), value));
    }
    std::fs::remove_file(dir.join(&outside)).unwrap();
    std::fs::remove_file(dir.join("assets").join(&inside)).unwrap();
    let _ = std::fs::remove_dir(dir.join("assets"));
    let _ = std::fs::remove_dir(&dir);
    for (uri, status, value) in &cache[1..2] {
        assert_eq!(*status, StatusCode::OK, "{uri}");
        assert_eq!(value.as_deref(), Some("no-cache"), "{uri}");
    }
    let (uri, status, value) = &cache[0];
    if *status == StatusCode::OK {
        assert_eq!(value.as_deref(), Some("no-cache"), "{uri}");
    }
    assert_eq!(
        cache[2].2.as_deref(),
        Some("public, max-age=31536000, immutable")
    );
}

#[tokio::test]
async fn not_imported_503_is_no_store() {
    let auth = Auth::new("admin", PASSWORD_HASH, &"k".repeat(32), true).unwrap();
    let driver = FakeDriver::new(router_state());
    driver.fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
    let app = Arc::new(App::new(
        Service::new(driver, FakeFetcher::new(), Store::open(&temp_db()).unwrap()),
        auth,
    ));
    assert!(app.import(NOW).await.is_err());
    let h = Harness {
        router: unifork::web::router(app.clone()),
        cookie: app.session_cookie(),
        app,
    };
    let request = Request::post("/api/v2/plan/discard")
        .header(header::COOKIE, &h.cookie)
        .body(Body::empty())
        .unwrap();
    let (status, cache) = cache_control(&h, request).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(cache.as_deref(), Some("no-store"));
}

#[tokio::test]
async fn exit_toggle_exemption_still_needs_session_and_same_site() {
    let h = Harness::new(Store::open_memory()).await;
    let uri = "/api/v2/exits/vpn1/enabled";
    let body = || Body::from(json!({"enabled": false}).to_string());
    let no_session = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body())
        .unwrap();
    let cross_site = Request::post(uri)
        .header(header::COOKIE, &h.cookie)
        .header(header::CONTENT_TYPE, "application/json")
        .header("sec-fetch-site", "cross-site")
        .body(body())
        .unwrap();
    for (request, expected) in [
        (no_session, StatusCode::UNAUTHORIZED),
        (cross_site, StatusCode::FORBIDDEN),
    ] {
        let (status, _) = cache_control(&h, request).await;
        assert_eq!(status, expected);
    }
    assert!(h.driver().state().exits[1].enabled, "nothing was written");
}

#[tokio::test]
async fn ui_asset_path_traversal_is_404() {
    let h = Harness::persistent().await;
    for uri in [
        "/ui/../Cargo.toml",
        "/ui/..%2fCargo.toml",
        "/ui/assets/../../Cargo.toml",
    ] {
        let (status, _) = h.send(Method::GET, uri, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
    let (status, _) = h.send(Method::GET, "/ui/missing.js", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Tests that drop throwaway files into `ui/dist` take turns.
static UI_DIST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Debug builds read `ui/dist` from disk, so a throwaway file stands in for a built asset.
#[tokio::test]
async fn ui_asset_is_served_immutable_without_session() {
    let _turn = UI_DIST.lock().await;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/dist/assets");
    std::fs::create_dir_all(&dir).unwrap();
    let name = format!("test-{}.js", std::process::id());
    std::fs::write(dir.join(&name), "export {}").unwrap();
    let h = Harness::persistent().await;
    let request = Request::get(format!("/ui/assets/{name}"))
        .body(Body::empty())
        .unwrap();
    let response = h.router.clone().oneshot(request).await.unwrap();
    std::fs::remove_file(dir.join(&name)).unwrap();
    let _ = std::fs::remove_dir(&dir);
    let _ = std::fs::remove_dir(dir.parent().unwrap());
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers();
    assert_eq!(
        headers[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .contains("javascript")
    );
}

#[tokio::test]
async fn events_api_filters_and_clamps() {
    let h = Harness::persistent().await;
    let (status, _) = send(&h.router, Method::GET, "/api/v2/events", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // One router loss and recovery, then a discard: three events of two objects.
    h.driver()
        .fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
    h.app.core().observe(NOW + 10).await;
    h.app.core().observe(NOW + 20).await;
    let (status, _) = h.send(Method::POST, "/api/v2/plan/discard", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, body) = h.send(Method::GET, "/api/v2/events", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let kinds: Vec<_> = body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["discard", "router_back", "router_lost"]);

    let (_, body) = h
        .send(Method::GET, "/api/v2/events?object=router&limit=5000", None)
        .await;
    let events = body["events"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert!(events.iter().all(|e| e["object"] == "router"));

    let (_, body) = h
        .send(Method::GET, "/api/v2/events?object=exit%3Awg1", None)
        .await;
    assert!(body["events"].as_array().unwrap().is_empty());
    let (_, body) = h.send(Method::GET, "/api/v2/events?limit=0", None).await;
    assert_eq!(body["events"].as_array().unwrap().len(), 1);
    assert_eq!(body["events"][0]["level"], "info");
}

#[tokio::test]
async fn tick_journals_router_loss_before_the_first_import() {
    let auth = Auth::new("admin", PASSWORD_HASH, &"k".repeat(32), true).unwrap();
    let driver = FakeDriver::new(router_state());
    let app = Arc::new(App::new(
        Service::new(driver, FakeFetcher::new(), Store::open(&temp_db()).unwrap()),
        auth,
    ));
    // Each tick: the import read fails, then the observation read fails.
    for _ in 0..2 {
        for _ in 0..2 {
            app.core()
                .driver()
                .fail_next(FakeOp::Read, DriverError::Unavailable("timeout".into()));
        }
        app.tick(NOW).await;
    }
    let kinds = |events: Vec<unifork::model::Event>| -> Vec<String> {
        events.into_iter().rev().map(|e| e.kind).collect()
    };
    let events = app.core().events(None, 10).await.unwrap();
    assert_eq!(kinds(events), ["router_lost"]);

    app.tick(NOW + 30).await;
    let events = app.core().events(None, 10).await.unwrap();
    assert_eq!(kinds(events), ["router_lost", "router_back"]);
}

/// A hand edit of tracked addresses shows on the model and is resolved by keeping them.
#[tokio::test]
async fn hand_edit_shows_on_the_model_and_can_be_kept() {
    let h = Harness::persistent().await;
    answer(&h, "a.example.com", &["203.0.113.1"]);
    let id = h
        .create_destination(domains_body("Tracked", &["a.example.com"]))
        .await;
    let (status, _) = h
        .send(Method::POST, "/api/v2/settings/refresh/status", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, model) = h.send(Method::GET, "/api/v2/model", None).await;
    let group = group_id(&model, "Group 1");
    h.routing(id, json!({"groups": [group], "exits": ["vpn1"]}))
        .await;
    let (status, report) = h
        .send(
            Method::POST,
            "/api/v2/plan/apply",
            Some(json!({"confirmed": []})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    let rule = h
        .driver()
        .state()
        .rules
        .into_iter()
        .find(|r| r.name == "Tracked")
        .unwrap();
    h.driver().external_edit(rule.id.as_ref().unwrap(), |r| {
        r.target = RuleTarget::Addresses {
            values: vec![
                AddressValue::parse("203.0.113.1").unwrap(),
                AddressValue::parse("203.0.113.9").unwrap(),
            ],
            ports: Default::default(),
        };
    });
    h.app.core().refresh();

    let entry = h.destination_entry(id).await;
    assert_eq!(entry["hand_edit"]["router_count"], 2, "{entry}");
    assert_eq!(entry["hand_edit"]["tracked_count"], 1);
    assert_eq!(entry["hand_edit"]["added"], json!(["203.0.113.9/32"]));

    let path = format!("/api/v2/destinations/{id}/hand-edit/keep");
    let stale = json!({ "revision": "an older look" });
    let (status, _) = h.send(Method::POST, &path, Some(stale)).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "the rule moved since it was shown"
    );
    let seen = json!({ "revision": entry["hand_edit"]["revision"] });
    let (status, body) = h.send(Method::POST, &path, Some(seen.clone())).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let entry = h.destination_entry(id).await;
    assert_eq!(entry["hand_edit"], Value::Null);
    assert_eq!(entry["applied"]["kind"], "Addresses");
    let (status, _) = h.send(Method::POST, &path, Some(seen)).await;
    assert_eq!(status, StatusCode::CONFLICT, "nothing left to resolve");
}
