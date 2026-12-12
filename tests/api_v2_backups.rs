#![cfg(feature = "fake-driver")]

mod common;

use std::{fs, path::PathBuf};

use axum::{
    body::{Body, Bytes, to_bytes},
    http::{Method, Request, StatusCode, header},
    response::Response,
};
use common::{Harness, NOW, send, temp_db};
use rusqlite::Connection;
use serde_json::{Value, json};
use tower::ServiceExt;
use unifork::store::{Store, backups::UPLOAD_LIMIT};

const BACKUPS: &str = "/api/v2/backups";
const SETTINGS: &str = "/api/v2/settings/backups";
const UPLOAD: &str = "/api/v2/backups/upload/restore";

struct Fixture {
    h: Harness,
    path: PathBuf,
}

impl Fixture {
    async fn new() -> Self {
        let path = temp_db();
        let h = Harness::new(Store::open(&path).unwrap()).await;
        Self { h, path }
    }

    async fn create(&self) -> Value {
        let (status, entry) = self.h.send(Method::POST, BACKUPS, None).await;
        assert_eq!(status, StatusCode::CREATED, "{entry}");
        entry
    }

    async fn list(&self) -> Vec<Value> {
        let (status, list) = self.h.send(Method::GET, BACKUPS, None).await;
        assert_eq!(status, StatusCode::OK, "{list}");
        assert_eq!(list["available"], true);
        list["backups"].as_array().unwrap().clone()
    }

    async fn configure(&self, edit: impl FnOnce(&mut Value)) {
        let (status, mut settings) = self.h.send(Method::GET, SETTINGS, None).await;
        assert_eq!(status, StatusCode::OK);
        edit(&mut settings);
        let (status, result) = self
            .h
            .send(Method::PUT, SETTINGS, Some(settings.clone()))
            .await;
        assert_eq!(status, StatusCode::OK, "{result}");
        assert_eq!(result, settings);
    }

    async fn restore(&self, entry: &Value) -> (StatusCode, Value) {
        self.h
            .send(Method::POST, &format!("{}/restore", uri(entry)), None)
            .await
    }

    async fn request(&self, method: Method, uri: &str, body: Body) -> Response {
        self.h
            .router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header(header::COOKIE, &self.h.cookie)
                    .header(header::CONTENT_TYPE, "application/octet-stream")
                    .body(body)
                    .unwrap(),
            )
            .await
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(self.path.parent().unwrap()).ok();
    }
}

fn id(entry: &Value) -> &str {
    entry["id"].as_str().unwrap()
}

fn uri(entry: &Value) -> String {
    format!("{BACKUPS}/{}", id(entry))
}

#[tokio::test]
async fn authenticated_catalog_and_live_restore_round_trip() {
    let f = Fixture::new().await;
    assert_eq!(
        send(&f.h.router, Method::GET, BACKUPS, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (_, original) = f.h.send(Method::GET, "/api/v2/model", None).await;
    let entry = f.create().await;
    assert_eq!(entry["kind"], "manual");
    assert_eq!(entry["reason"], "manual");
    assert_eq!(entry["app_version"], env!("CARGO_PKG_VERSION"));
    assert!(entry["schema_version"].as_i64().unwrap() >= 3);
    assert!(entry["created_at"].as_i64().unwrap() >= NOW);
    assert_eq!(f.list().await, vec![entry.clone()]);
    let response = f.request(Method::GET, &uri(&entry), Body::empty()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_DISPOSITION],
        format!("attachment; filename=\"{}.sqlite\"", id(&entry))
    );
    let download = to_bytes(response.into_body(), UPLOAD_LIMIT).await.unwrap();
    assert_eq!(entry["size"].as_u64().unwrap(), download.len() as u64);
    assert!(download.starts_with(b"SQLite format 3\0"));

    let (status, _) =
        f.h.send(
            Method::POST,
            "/api/v2/groups",
            Some(json!({"name": "New", "all": true})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, changed) = f.h.send(Method::GET, "/api/v2/model", None).await;
    assert_ne!(original["groups"], changed["groups"]);
    let reads_before = f.h.driver().read_count();
    let rules_before = format!("{:?}", f.h.driver().state().rules);

    assert_eq!(f.restore(&entry).await.0, StatusCode::NO_CONTENT);
    assert_eq!(f.h.driver().read_count(), reads_before);
    assert_eq!(format!("{:?}", f.h.driver().state().rules), rules_before);
    let (_, restored) = f.h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(restored["groups"], original["groups"]);
    let list = f.list().await;
    assert_eq!(list[0]["reason"], "before-restore");
    assert_eq!(list[0]["kind"], "automatic");
    assert_eq!(f.restore(&list[0]).await.0, StatusCode::NO_CONTENT);
    let (_, recovered) = f.h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(recovered["groups"], changed["groups"]);

    assert_eq!(
        f.h.send(Method::DELETE, &uri(&entry), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        f.request(Method::POST, UPLOAD, Body::from(download))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert!(f.list().await.iter().any(|entry| entry["kind"] == "manual"));
    let (_, uploaded) = f.h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(uploaded["groups"], original["groups"]);
}

#[tokio::test]
async fn restores_the_first_public_release_backup_without_editing_it() {
    let f = Fixture::new().await;
    let dir = f.path.parent().unwrap().join("backups");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1700000000_0_00000000000000000000000000000000_manual_0.0.1_3.sqlite");
    let candidate = Connection::open(&path).unwrap();
    candidate
        .execute_batch(include_str!("../src/store/schema-v3.sql"))
        .unwrap();
    candidate
        .execute_batch(include_str!("fixtures/store/0.0.1-data.sql"))
        .unwrap();
    drop(candidate);
    let original = fs::read(&path).unwrap();
    let entry = f.list().await.pop().unwrap();

    let (status, body) = f.restore(&entry).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(fs::read(path).unwrap(), original);
    let restored = Connection::open(&f.path).unwrap();
    let setting = || {
        restored
            .query_row(
                "SELECT value_json FROM settings WHERE key = 'migration-test'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap()
    };
    assert_eq!(setting(), r#"{"kept":true}"#);

    restored
        .execute("DELETE FROM settings WHERE key = 'migration-test'", [])
        .unwrap();
    let response = f.request(Method::POST, UPLOAD, Body::from(original)).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(setting(), r#"{"kept":true}"#);
}

#[tokio::test]
async fn rejects_bad_integrity_and_unsupported_schema_versions() {
    let f = Fixture::new().await;
    let entry = f.create().await;
    let path = f
        .path
        .parent()
        .unwrap()
        .join("backups")
        .join(format!("{}.sqlite", id(&entry)));
    let valid = fs::read(&path).unwrap();
    let mut broken = valid.clone();
    broken[100] = 0xff;
    assert_eq!(
        f.request(Method::POST, UPLOAD, Body::from(broken))
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    for version in [2, entry["schema_version"].as_i64().unwrap() + 1] {
        let candidate = Connection::open(&path).unwrap();
        candidate
            .pragma_update(None, "user_version", version)
            .unwrap();
        drop(candidate);
        let (status, body) = f.restore(&entry).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(
            body.as_str()
                .unwrap()
                .contains(&format!("schema v{version}"))
        );
    }
    fs::write(&path, valid).unwrap();
    assert_eq!(f.list().await.len(), 1);
    assert_eq!(f.restore(&entry).await.0, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn rejects_traversal_and_oversized_uploads() {
    let f = Fixture::new().await;
    for (method, tail) in [
        (Method::GET, ""),
        (Method::DELETE, ""),
        (Method::POST, "/restore"),
    ] {
        assert_eq!(
            f.h.send(method, &format!("{BACKUPS}/..%2fstate.db{tail}"), None)
                .await
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let chunk = Bytes::from(vec![0; 1024 * 1024]);
    let payload = futures_util::stream::iter(
        (0..=UPLOAD_LIMIT / chunk.len()).map(move |_| Ok::<_, std::io::Error>(chunk.clone())),
    );
    let response = f
        .request(Method::POST, UPLOAD, Body::from_stream(payload))
        .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(f.list().await.is_empty());
}

#[tokio::test]
async fn memory_reports_backups_as_unavailable() {
    let h = Harness::new(Store::open_memory()).await;
    let (status, list) = h.send(Method::GET, BACKUPS, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        list,
        json!({"available": false, "directory": null, "backups": []})
    );
    assert_eq!(
        h.send(Method::GET, SETTINGS, None).await,
        (StatusCode::OK, Value::Null)
    );
    assert_eq!(
        h.send(Method::POST, BACKUPS, None).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[tokio::test]
async fn scheduler_uses_injected_utc_time_and_retains_only_the_newest_automatic() {
    let f = Fixture::new().await;
    let (_, defaults) = f.h.send(Method::GET, SETTINGS, None).await;
    assert_eq!(
        defaults,
        json!({
            "enabled": true, "schedule": "daily", "weekday": 0, "minute": 180,
            "before_apply": true, "before_restore": true, "before_update": true, "keep": 7
        })
    );
    f.configure(|s| {
        s["schedule"] = "weekly".into();
        s["keep"] = 1.into();
    })
    .await;
    let manual = f.create().await;
    // 2023-11-20 at 03:00 UTC, a Monday.
    let monday = 1_700_449_200;
    for time in [monday - 1, monday - 86_400] {
        f.h.app.core().tick_backups(time).await.unwrap();
    }
    assert_eq!(f.list().await, vec![manual.clone()]);
    f.h.app.core().tick_backups(monday).await.unwrap();
    f.h.app.core().tick_backups(monday + 30).await.unwrap();
    let first = f.list().await;
    assert_eq!(first.len(), 2);
    assert!(
        first
            .iter()
            .any(|entry| entry["created_at"] == monday && entry["reason"] == "schedule")
    );

    let next_week = monday + 7 * 86_400;
    f.h.app.core().tick_backups(next_week).await.unwrap();
    let latest = f.list().await;
    assert_eq!(latest.len(), 2);
    assert!(latest.contains(&manual));
    let automatic = latest
        .iter()
        .find(|entry| entry["kind"] == "automatic")
        .unwrap();
    assert_eq!(automatic["created_at"], next_week);
    assert_eq!(
        f.h.send(Method::DELETE, &uri(automatic), None).await.0,
        StatusCode::NO_CONTENT
    );
    f.h.app.core().tick_backups(next_week + 30).await.unwrap();
    assert_eq!(f.list().await, vec![manual]);
}

#[tokio::test]
async fn apply_captures_the_draft_before_promotion() {
    let f = Fixture::new().await;
    let (status, _) =
        f.h.send(
            Method::POST,
            "/api/v2/groups",
            Some(json!({"name": "Draft", "all": true})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, before) = f.h.send(Method::GET, "/api/v2/model", None).await;
    let (status, report) =
        f.h.send(Method::POST, "/api/v2/plan/apply", Some(json!({})))
            .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    let (_, applied) = f.h.send(Method::GET, "/api/v2/model", None).await;
    assert_ne!(applied["groups"], before["groups"]);
    let backups = f.list().await;
    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0]["reason"], "before-apply");
    assert_eq!(f.restore(&backups[0]).await.0, StatusCode::NO_CONTENT);
    let (_, restored) = f.h.send(Method::GET, "/api/v2/model", None).await;
    assert_eq!(restored["groups"], before["groups"]);
}
