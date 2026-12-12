use std::sync::{Arc, atomic::Ordering};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::stream;
use tokio::{io::AsyncReadExt, sync::OwnedMutexGuard};

use super::{App, api::ApiError, clock};
use crate::{
    driver::RouterDriver,
    fetch::Fetcher,
    store::{
        StoreError,
        backups::{BackupList, RestoreSource, Settings, UPLOAD_LIMIT},
    },
};

type AppState<D, F> = State<Arc<App<D, F>>>;

pub(super) fn routes<D: RouterDriver, F: Fetcher>() -> Router<Arc<App<D, F>>> {
    Router::new()
        .route("/backups", get(list::<D, F>).post(create::<D, F>))
        .route(
            "/backups/{id}",
            get(download::<D, F>).delete(remove::<D, F>),
        )
        .route("/backups/{id}/restore", post(restore::<D, F>))
        .route("/backups/upload/restore", post(upload::<D, F>))
        .route(
            "/settings/backups",
            get(settings::<D, F>).put(save_settings::<D, F>),
        )
}

async fn list<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
) -> Result<Json<BackupList>, ApiError> {
    Ok(Json(app.core().store().list_backups().await?))
}

async fn create<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
) -> Result<impl IntoResponse, ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(app.core().store().create_backup(clock()).await?),
    ))
}

async fn download<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    require_storage(&app)?;
    let file = app.core().store().open_backup(id.clone()).await?;
    let stream = stream::try_unfold(tokio::fs::File::from_std(file), |mut file| async move {
        let mut bytes = vec![0; 64 * 1024];
        let count = file.read(&mut bytes).await?;
        bytes.truncate(count);
        Ok::<_, std::io::Error>((count != 0).then_some((bytes, file)))
    });
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".into()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{id}.sqlite\""),
            ),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}

async fn remove<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    app.core().store().delete_backup(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn restore<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    restore_database(app, RestoreSource::Stored(id), None).await
}

async fn upload<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    request: Request,
) -> Result<StatusCode, ApiError> {
    // Limit memory across uploads too, without holding the database gate while receiving bytes.
    let upload = app.backup_upload.clone().try_lock_owned().map_err(|_| {
        ApiError::Status(
            StatusCode::CONFLICT,
            "another backup upload is in progress".into(),
        )
    })?;
    let bytes = to_bytes(request.into_body(), UPLOAD_LIMIT)
        .await
        .map_err(|error| {
            let limited = std::error::Error::source(&error).is_some_and(|cause| {
                cause
                    .downcast_ref::<http_body_util::LengthLimitError>()
                    .is_some()
            });
            if limited {
                ApiError::Status(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "backup upload exceeds 64 MiB".into(),
                )
            } else {
                ApiError::Status(
                    StatusCode::BAD_REQUEST,
                    "could not read backup upload".into(),
                )
            }
        })?;
    restore_database(app, RestoreSource::Upload(bytes), Some(upload)).await
}

async fn restore_database<D: RouterDriver, F: Fetcher>(
    app: Arc<App<D, F>>,
    source: RestoreSource,
    upload: Option<OwnedMutexGuard<()>>,
) -> Result<StatusCode, ApiError> {
    // Complete cache invalidation even if the client drops the request.
    tokio::spawn(async move {
        let _upload = upload;
        let _exclusive = app.database_requests.write().await;
        app.core().restore_backup(source, clock()).await?;
        app.updates.forget_cached_check().await;
        // An intentionally empty restored database is still a completed initialization.
        app.imported.store(true, Ordering::Release);
        Ok(StatusCode::NO_CONTENT)
    })
    .await
    .map_err(|error| StoreError::Worker(error.to_string()))?
}

async fn settings<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
) -> Result<Json<Option<Settings>>, ApiError> {
    Ok(Json(app.core().store().backup_settings().await?))
}

async fn save_settings<D: RouterDriver, F: Fetcher>(
    State(app): AppState<D, F>,
    Json(settings): Json<Settings>,
) -> Result<Json<Settings>, ApiError> {
    Ok(Json(
        app.core().store().set_backup_settings(settings).await?,
    ))
}

fn require_storage<D: RouterDriver, F: Fetcher>(app: &App<D, F>) -> Result<(), ApiError> {
    if app.core().persistent() {
        Ok(())
    } else {
        Err(ApiError::Status(
            StatusCode::SERVICE_UNAVAILABLE,
            "storage not configured".into(),
        ))
    }
}
