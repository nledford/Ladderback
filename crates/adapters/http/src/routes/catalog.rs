//! Catalog route handlers.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::{AppState, CatalogError, api_tokens, unavailable};

/// The configured plans: what the operations page can start.
pub(crate) async fn list_plans(State(state): State<AppState>) -> Response {
    match state.catalog.plans().await {
        Ok(plans) => (StatusCode::OK, axum::Json(plans)).into_response(),
        Err(CatalogError::Unavailable { code, args, detail }) => unavailable(code, args, detail),
    }
}

/// `GET /api/v1/status`: the status summary (§4.6), with what the Full
/// Disk Access probe found last, each operation in it as the program asking
/// may see it.
pub(crate) async fn read_status(
    State(state): State<AppState>,
    granted: Option<axum::Extension<api_tokens::Granted>>,
) -> Response {
    match state.catalog.status(state.full_disk_access.state()).await {
        Ok(status) => {
            let status = match granted {
                Some(axum::Extension(api_tokens::Granted(held))) => {
                    api_tokens::status_shown(held, status)
                }
                None => status,
            };
            (StatusCode::OK, axum::Json(status)).into_response()
        }
        Err(CatalogError::Unavailable { code, args, detail }) => unavailable(code, args, detail),
    }
}

/// The configured repositories: what the Repositories page lists and the
/// snapshots page can pick from.
pub(crate) async fn list_repositories(State(state): State<AppState>) -> Response {
    match state.catalog.repositories().await {
        Ok(repositories) => (StatusCode::OK, axum::Json(repositories)).into_response(),
        Err(CatalogError::Unavailable { code, args, detail }) => unavailable(code, args, detail),
    }
}
