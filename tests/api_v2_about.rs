#![cfg(feature = "fake-driver")]

mod common;

use axum::http::{Method, StatusCode};
use common::{Harness, send, temp_db};
use serde_json::json;
use unifork::{build_info::build_info, driver::RouterDriver, store::Store};

#[tokio::test]
async fn about_requires_a_session_and_reports_runtime_metadata() {
    let path = temp_db();
    let h = Harness::new(Store::open(&path).unwrap()).await;
    let uri = "/api/v2/about";
    assert_eq!(
        send(&h.router, Method::GET, uri, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, about) = h.send(Method::GET, uri, None).await;
    assert_eq!(status, StatusCode::OK);
    let build = build_info();
    assert_eq!(about["version"], build.version);
    assert_eq!(about["commit"], build.commit);
    assert_eq!(about["date"], build.date);
    assert_eq!(about["target"], build.target);
    assert!(matches!(
        about["install_method"].as_str(),
        Some("docker" | "systemd" | "other")
    ));
    assert_eq!(about["site"], h.driver().info().site);
    assert_eq!(about["router_version"], "0.0.0-fake");
    assert_eq!(
        about["database_size_bytes"],
        std::fs::metadata(&path).unwrap().len()
    );
    assert!(about["uptime_seconds"].as_u64().is_some());
    drop(h);
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn disabled_check_now_returns_the_last_status_without_checking() {
    let h = Harness::new(Store::open_memory()).await;
    let uri = "/api/v2/about/updates";
    let check = "/api/v2/about/updates/check";
    assert_eq!(
        send(&h.router, Method::POST, check, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, initial) = h.send(Method::GET, uri, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(initial["enabled"], true);
    let (status, disabled) = h
        .send(Method::PUT, uri, Some(json!({ "enabled": false })))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(disabled["enabled"], false);
    let (status, result) = h.send(Method::POST, check, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(result, disabled);
    assert!(result["checked_at"].is_null());
}
