//! The Svelte interface built into `ui/dist` and embedded into the binary.

use axum::{
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

/// Debug builds read the folder from disk; release builds embed it. A missing
/// folder is fine: the page then falls back to the placeholder.
#[derive(RustEmbed)]
#[folder = "ui/dist"]
#[allow_missing = true]
struct UiAssets;

/// Vite puts a content hash in every asset name, so they never change.
const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// Files outside `assets/` keep their names between builds.
const REVALIDATE: &str = "no-cache";

/// The built `index.html`, if the UI was built.
pub(super) fn index() -> Option<Response> {
    let file = UiAssets::get("index.html")?;
    Some(
        (
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            file.data.into_owned(),
        )
            .into_response(),
    )
}

/// The media types a Vite build emits; anything else is opaque bytes.
fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/vnd.microsoft.icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// `GET /ui/{*path}`: a built file by its path under `ui/dist`.
pub(super) async fn asset(Path(path): Path<String>) -> Response {
    if path.split('/').any(|part| part == "..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(file) = UiAssets::get(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let cache = if path.starts_with("assets/") {
        IMMUTABLE
    } else {
        REVALIDATE
    };
    (
        [
            (header::CONTENT_TYPE, content_type(&path)),
            (header::CACHE_CONTROL, cache),
        ],
        file.data.into_owned(),
    )
        .into_response()
}
