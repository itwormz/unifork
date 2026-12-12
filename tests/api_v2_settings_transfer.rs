#![cfg(feature = "fake-driver")]

mod common;

use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use common::Harness;
use serde_json::{Value, json};
use tower::ServiceExt;
use unifork::{
    driver::RouterInfo,
    model::{ExitId, GroupId, Members},
};

const EXPORT: &str = "/api/v2/settings/export";
const PREVIEW: &str = "/api/v2/settings/import/preview";
const CONFIRM: &str = "/api/v2/settings/import/confirm";

async fn request(
    h: &Harness,
    path: &str,
    body: Vec<u8>,
    token: Option<&str>,
    replace: bool,
) -> Response {
    let mut request = Request::builder()
        .method(if path == EXPORT {
            Method::GET
        } else {
            Method::POST
        })
        .uri(path)
        .header(header::COOKIE, &h.cookie);
    if let Some(token) = token {
        request = request.header("x-unifork-import-token", token);
    }
    if replace {
        request = request.header("x-unifork-replace-drafts", "true");
    }
    h.router
        .clone()
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap()
}

async fn checked(response: Response) -> Value {
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    serde_json::from_slice(&body).unwrap()
}

async fn export(h: &Harness) -> Value {
    let response = request(h, EXPORT, vec![], None, false).await;
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let disposition = response.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap();
    assert!(disposition.starts_with("attachment; filename=\"unifork-settings-"));
    checked(response).await
}

async fn preview(h: &Harness, file: &Value) -> Value {
    checked(request(h, PREVIEW, serde_json::to_vec(file).unwrap(), None, false).await).await
}

async fn confirm(h: &Harness, file: &Value, preview: &Value, replace: bool) -> Response {
    request(
        h,
        CONFIRM,
        serde_json::to_vec(file).unwrap(),
        preview["token"].as_str(),
        replace,
    )
    .await
}

async fn model(h: &Harness) -> Value {
    h.send(Method::GET, "/api/v2/model", None).await.1
}

#[tokio::test]
async fn export_import_round_trip_creates_no_drafts() {
    let h = Harness::persistent().await;
    let file = export(&h).await;
    assert_eq!(file["format"], "unifork-settings");
    assert_eq!(file["version"], 1);
    let preview = preview(&h, &file).await;
    assert_eq!(preview["changes"], json!([]));
    assert_eq!(preview["unresolved"], json!([]));
    assert_eq!(preview["replaces_drafts"], false);
    checked(confirm(&h, &file, &preview, false).await).await;
    assert_eq!(model(&h).await["pending"], 0);
    assert_eq!(h.driver().write_attempts(), 0);
}

#[tokio::test]
async fn replacement_preserves_applied_until_normal_apply() {
    let h = Harness::persistent().await;
    let mut file = export(&h).await;
    let initial = model(&h).await;
    file["groups"][0]["name"] = json!("Office");
    file["groups"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": 101, "name": "Everyone", "members": "All"}));
    file["destinations"].as_array_mut().unwrap().pop().unwrap();
    file["exits"]["wan1"]["label"] = json!("Main uplink");
    file["refresh"]["resolvers"] = json!(["192.0.2.53"]);
    let preview = preview(&h, &file).await;
    let changes = preview["changes"].as_array().unwrap();
    for (action, kind) in [
        ("changed", "group"),
        ("added", "group"),
        ("removed", "destination"),
        ("added", "exit_label"),
        ("changed", "refresh"),
    ] {
        assert!(
            changes
                .iter()
                .any(|change| change["action"] == action && change["kind"] == kind),
            "{changes:?}"
        );
    }
    assert_eq!(model(&h).await["pending"], 0);
    checked(confirm(&h, &file, &preview, false).await).await;
    let current = model(&h).await;
    assert_eq!(
        current["groups"][0]["applied"],
        initial["groups"][0]["applied"]
    );
    assert_eq!(current["groups"][0]["draft"]["Upsert"]["name"], "Office");
    assert!(
        current["destinations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["draft"] == "Delete")
    );
    assert_eq!(current["pending"], 4);
    assert!(h.plan_ids().await.contains(&"settings:portable".to_owned()));
    assert_eq!(h.driver().write_attempts(), 0);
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
            .any(|item| item["id"] == "settings:portable" && item["result"] == "applied")
    );
    let applied = export(&h).await;
    assert_eq!(applied["exits"]["wan1"]["label"], "Main uplink");
    assert_eq!(applied["refresh"]["resolvers"], json!(["192.0.2.53"]));
}

#[tokio::test]
async fn resolves_known_members_and_reports_every_missing_reference() {
    let mut state = common::router_state();
    let mut backup_exit = state.exits[1].clone();
    backup_exit.id = ExitId("vpn2".into());
    backup_exit.name = "Backup tunnel".into();
    state.exits.push(backup_exit);
    let h = Harness::with_router(
        unifork::store::Store::open(&common::temp_db()).unwrap(),
        unifork::fetch::fake::FakeFetcher::new(),
        state,
    )
    .await;
    let mut file = export(&h).await;
    file["networks"]["old-lan"] = json!("LAN");
    file["groups"][0]["members"] = json!({ "Some": {
        "networks": ["old-lan", "missing-lan"], "devices": ["02:00:00:00:00:99"]
    }});
    file["exits"]["old-vpn"] = json!({"name": "Tunnel", "kind": "WireGuard", "label": null});
    file["destinations"][0]["destination"]["exits"] = json!(["old-vpn", "missing-exit", "vpn2"]);
    let preview = preview(&h, &file).await;
    let missing = preview["unresolved"].as_array().unwrap();
    assert_eq!(missing.len(), 3);
    for code in ["network", "device", "exit"] {
        assert!(
            missing.iter().any(|item| item["code"] == code),
            "{missing:?}"
        );
    }
    checked(confirm(&h, &file, &preview, false).await).await;
    let current = model(&h).await;
    assert_eq!(
        current["destinations"][0]["draft"]["Upsert"]["exits"],
        json!(["vpn1", "vpn2"])
    );
    assert_eq!(h.driver().write_attempts(), 0);
}

#[tokio::test]
async fn export_uses_an_allowlist_and_never_uses_drafts() {
    let h = Harness::persistent().await;
    h.driver().set_info(RouterInfo {
        kind: "UniFi".into(),
        controller: "https://fake-router-secret.example".into(),
        site: "fake-router-site-secret".into(),
        auth: "token",
        ca_pinned: true,
    });
    h.app
        .edit(|repo| {
            repo.save_group_draft(Some(GroupId(1)), "Draft-only name".into(), Members::All)?;
            for key in [
                "router_url",
                "router_token",
                "api_key",
                "tls_pin",
                "admin_user",
                "admin_hash",
                "session_key",
                "vpn_private_key",
                "vpn_password",
            ] {
                repo.set_setting(key, json!(format!("fake-{key}-secret")))?;
            }
            let mut destination = repo.destinations()?.remove(0).applied.unwrap();
            destination.list_url = Some(
                "https://fake-user:fake-password@lists.example.com/path?token=fake-query-secret"
                    .into(),
            );
            let id = destination.id;
            repo.save_destination_draft(Some(id), destination, repo.applied_addresses(id)?)?;
            repo.promote(unifork::store::Entity::Destination(id))?;
            repo.set_exit_label(&ExitId("vpn1".into()), "Work VPN")
        })
        .await
        .unwrap();
    let file = export(&h).await;
    let text = file.to_string();
    for secret in [
        "fake-",
        "Draft-only name",
        common::PASSWORD_HASH,
        &"k".repeat(32),
    ] {
        assert!(!text.contains(secret), "found {secret}");
    }
    assert_eq!(file["exits"]["vpn1"]["label"], "Work VPN");
}

#[tokio::test]
async fn validates_header_json_and_size() {
    let h = Harness::persistent().await;
    for (body, status, message) in [
        (
            br#"{"format":"unifork-settings","version":2}"#.to_vec(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "Unsupported settings file version",
        ),
        (
            br#"{"format":"other","version":1}"#.to_vec(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "Unknown settings file format",
        ),
        (b"{".to_vec(), StatusCode::UNPROCESSABLE_ENTITY, "EOF"),
        (
            vec![b' '; 8 * 1024 * 1024 + 1],
            StatusCode::PAYLOAD_TOO_LARGE,
            "8 MiB",
        ),
    ] {
        let response = request(&h, PREVIEW, body, None, false).await;
        assert_eq!(response.status(), status);
        let text = to_bytes(response.into_body(), 4096).await.unwrap();
        assert!(String::from_utf8_lossy(&text).contains(message), "{text:?}");
    }
    assert_eq!(model(&h).await["pending"], 0);
    assert_eq!(h.driver().write_attempts(), 0);
}

#[tokio::test]
async fn requires_matching_bytes_and_explicit_replacement_of_existing_drafts() {
    let h = Harness::persistent().await;
    let mut file = export(&h).await;
    let before_drafts = preview(&h, &file).await;
    h.app
        .edit(|repo| {
            repo.save_group_draft(None, "Local draft".into(), Members::All)?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(
        confirm(&h, &file, &before_drafts, true).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let current_preview = preview(&h, &file).await;
    assert_eq!(current_preview["replaces_drafts"], true);
    assert_eq!(
        confirm(&h, &file, &current_preview, false).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    file["exported_at"] = json!(123);
    assert_eq!(
        confirm(&h, &file, &current_preview, true).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(model(&h).await["pending"], 1);
    let updated = preview(&h, &file).await;
    checked(confirm(&h, &file, &updated, true).await).await;
    assert_eq!(model(&h).await["pending"], 0);
    assert_eq!(h.driver().write_attempts(), 0);
}

#[tokio::test]
async fn rejects_incomplete_records_and_invalid_routing() {
    let h = Harness::persistent().await;
    let original = export(&h).await;
    let mut missing = original.clone();
    missing["refresh"]
        .as_object_mut()
        .unwrap()
        .remove("ttl_min");
    let mut extra = original.clone();
    extra["destinations"][0]["destination"]["unexpected"] = json!(true);
    let mut wan_combined = original.clone();
    wan_combined["destinations"][0]["destination"]["exits"] = json!(["wan1", "vpn1"]);
    let mut invalid_port = original;
    invalid_port["destinations"][0]["destination"]["ports"] = json!([{"One": 0}]);
    for (file, message) in [
        (missing, "ttl_min"),
        (extra, "unknown field"),
        (wan_combined, "WAN can only"),
        (invalid_port, "invalid port"),
    ] {
        let response = request(&h, PREVIEW, serde_json::to_vec(&file).unwrap(), None, false).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let text = to_bytes(response.into_body(), 4096).await.unwrap();
        assert!(String::from_utf8_lossy(&text).contains(message), "{text:?}");
    }
    assert_eq!(model(&h).await["pending"], 0);
    assert_eq!(h.driver().write_attempts(), 0);
}

#[tokio::test]
async fn all_transfer_routes_require_a_session() {
    let h = Harness::persistent().await;
    for (path, method) in [
        (EXPORT, Method::GET),
        (PREVIEW, Method::POST),
        (CONFIRM, Method::POST),
    ] {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .body(Body::empty())
            .unwrap();
        let response = h.router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
}
