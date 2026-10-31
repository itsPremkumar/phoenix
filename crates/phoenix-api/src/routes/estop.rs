//! The emergency stop routes.
//!
//! Cancelling a run stops the work in flight. The sentinel stops the work that has not
//! started: while one is holding, no new run begins. Raising one and releasing one are
//! operator actions, so the routes record who did it.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_storage_surrealdb::estop::{Estop, SCOPE_GLOBAL, SCOPE_OWNER};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The emergency stop routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/estop", get(read_estop).post(raise_estop))
        .route("/api/estops", get(list_estops))
        .route("/api/estop/{id}/clear", post(clear_estop))
}

/// The query for the history.
#[derive(Debug, Deserialize)]
pub struct EstopQuery {
    /// The maximum number of sentinels to return.
    limit: Option<usize>,
}

/// The body of a raise.
#[derive(Debug, Deserialize)]
pub struct RaiseRequest {
    /// The scope: `global` or `owner`.
    #[serde(default)]
    pub scope: Option<String>,
    /// Why the sentinel is being raised.
    pub reason: String,
}

/// The body of a release.
#[derive(Debug, Deserialize)]
pub struct ClearRequest {
    /// The note left when the sentinel is released.
    #[serde(default)]
    pub note: Option<String>,
}

/// The JSON shape of one sentinel.
fn estop_json(estop: &Estop) -> serde_json::Value {
    json!({
        "id": estop.id,
        "scope": estop.scope,
        "reason": estop.reason,
        "raised_by": estop.raised_by,
        "state": estop.state,
        "active": estop.is_active(),
        "created_at": estop.created_at,
        "cleared_at": estop.cleared_at,
        "cleared_by": estop.cleared_by,
        "note": estop.note,
    })
}

/// The sentinel that is holding, if there is one.
async fn read_estop(State(state): State<AppState>) -> Response {
    match state.estop_repository().global_estop().await {
        Ok(Some(estop)) => Json(json!({"data": estop_json(&estop)})).into_response(),
        Ok(None) => Json(json!({"data": serde_json::Value::Null})).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Raise the sentinel.
async fn raise_estop(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<RaiseRequest>,
) -> Response {
    let scope = body.scope.unwrap_or_else(|| SCOPE_GLOBAL.to_string());
    let scope = scope.trim();
    if scope != SCOPE_GLOBAL && scope != SCOPE_OWNER {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "the scope must be `global` or `owner`",
        );
    }
    match state
        .estop_repository()
        .raise_estop(scope, &body.reason, &principal.id.to_string())
        .await
    {
        Ok(estop) => (
            StatusCode::CREATED,
            Json(json!({"data": estop_json(&estop)})),
        )
            .into_response(),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The sentinels, newest first.
async fn list_estops(State(state): State<AppState>, Query(query): Query<EstopQuery>) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    match state.estop_repository().list_estops(limit).await {
        Ok(estops) => Json(json!({
            "data": estops.iter().map(estop_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Release the sentinel.
async fn clear_estop(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(id): Path<String>,
    Json(body): Json<ClearRequest>,
) -> Response {
    match state
        .estop_repository()
        .clear_estop(&id, &principal.id.to_string(), body.note.as_deref())
        .await
    {
        Ok(Some(estop)) => Json(json!({"data": estop_json(&estop)})).into_response(),
        Ok(None) => crate::api_error(
            StatusCode::NOT_FOUND,
            "no sentinel with that identifier is holding",
        ),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}
