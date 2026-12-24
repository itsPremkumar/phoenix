use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_storage_surrealdb::estop::{Estop, SCOPE_GLOBAL, SCOPE_OWNER};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/estop", get(read_estop).post(raise_estop))
        .route("/api/estops", get(list_estops))
        .route("/api/estop/{id}/clear", post(clear_estop))
}

#[derive(Debug, Deserialize)]
pub struct EstopQuery {
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct RaiseRequest {
    #[serde(default)]
    pub scope: Option<String>,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
pub struct ClearRequest {
    #[serde(default)]
    pub note: Option<String>,
}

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

async fn read_estop(State(state): State<AppState>) -> Response {
    match state.estop_repository().global_estop().await {
        Ok(Some(estop)) => Json(json!({"data": estop_json(&estop)})).into_response(),
        Ok(None) => Json(json!({"data": serde_json::Value::Null})).into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn raise_estop(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Json(body): Json<RaiseRequest>,
) -> Response {
    let scope = body.scope.unwrap_or_else(|| SCOPE_GLOBAL.to_string());
    let scope = scope.trim();
    if scope != SCOPE_GLOBAL && scope != SCOPE_OWNER {
        return phoenix_api_kernel::api_error(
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
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

async fn list_estops(State(state): State<AppState>, Query(query): Query<EstopQuery>) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    match state.estop_repository().list_estops(limit).await {
        Ok(estops) => Json(json!({
            "data": estops.iter().map(estop_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn clear_estop(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
    Json(body): Json<ClearRequest>,
) -> Response {
    match state
        .estop_repository()
        .clear_estop(&id, &principal.id.to_string(), body.note.as_deref())
        .await
    {
        Ok(Some(estop)) => Json(json!({"data": estop_json(&estop)})).into_response(),
        Ok(None) => phoenix_api_kernel::api_error(
            StatusCode::NOT_FOUND,
            "no sentinel with that identifier is holding",
        ),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}
