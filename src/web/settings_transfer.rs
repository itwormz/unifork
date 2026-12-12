use std::sync::Arc;

use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};

use super::{App, api::ApiError, clock};
use crate::{core::settings_transfer::MAX_BYTES, driver::RouterDriver, fetch::Fetcher};

pub(super) fn routes<D: RouterDriver, F: Fetcher>() -> Router<Arc<App<D, F>>> {
    Router::new()
        .route("/settings/export", get(export::<D, F>))
        .route("/settings/import/preview", post(preview::<D, F>))
        .route("/settings/import/confirm", post(confirm::<D, F>))
}

async fn export<D: RouterDriver, F: Fetcher>(
    State(app): State<Arc<App<D, F>>>,
) -> Result<Response, ApiError> {
    let now = clock();
    let bytes = app.core().export_settings(now).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"unifork-settings-{now}.json\""),
            ),
        ],
        bytes,
    )
        .into_response())
}

async fn preview<D: RouterDriver, F: Fetcher>(
    State(app): State<Arc<App<D, F>>>,
    request: Request,
) -> Result<Response, ApiError> {
    let data = app
        .core()
        .import_settings(
            body(request).await?,
            app.auth.settings_import_key(),
            None,
            false,
        )
        .await?;
    Ok(Json(data).into_response())
}

async fn confirm<D: RouterDriver, F: Fetcher>(
    State(app): State<Arc<App<D, F>>>,
    request: Request,
) -> Result<Response, ApiError> {
    let token = request
        .headers()
        .get("x-unifork-import-token")
        .and_then(|value| value.to_str().ok())
        .filter(|token| token.len() == 43)
        .ok_or_else(|| {
            ApiError::Status(
                StatusCode::BAD_REQUEST,
                "Valid import preview token required".into(),
            )
        })?
        .to_owned();
    let replaces_drafts = request
        .headers()
        .get("x-unifork-replace-drafts")
        .is_some_and(|value| value == "true");
    let data = app
        .core()
        .import_settings(
            body(request).await?,
            app.auth.settings_import_key(),
            Some(token),
            replaces_drafts,
        )
        .await?;
    Ok(Json(data).into_response())
}

async fn body(request: Request) -> Result<bytes::Bytes, ApiError> {
    to_bytes(request.into_body(), MAX_BYTES).await.map_err(|_| {
        ApiError::Status(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Settings upload exceeds 8 MiB or could not be read".into(),
        )
    })
}
