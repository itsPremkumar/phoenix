use axum::{
    extract::{FromRequestParts, State},
    http::{request::Parts, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use phoenix_core::PhoenixError;
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::estop::SCOPE_GLOBAL;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::estop::EstopController;
use crate::repair::RepairDiagnostician;

#[derive(Clone)]
pub struct GovernanceApiState {
    pub estop: Arc<EstopController>,
}

#[derive(Deserialize)]
pub struct EngageEstopRequest {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Deserialize)]
pub struct ReleaseEstopRequest {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Deserialize)]
pub struct DiagnoseRequest {
    pub error_message: String,
}

/// The authenticated caller of a stop operation.
///
/// The emergency stop is a safety control: an anonymous request may read its
/// status but may never engage or release it. This mirrors the API governance
/// route, which only reaches its handlers through the authenticated API layer.
pub struct StopOperator(pub Principal);

impl FromRequestParts<GovernanceApiState> for StopOperator {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &GovernanceApiState,
    ) -> Result<Self, Self::Rejection> {
        let principal = parts
            .extensions
            .get::<Principal>()
            .cloned()
            .unwrap_or_else(Principal::anonymous);
        if principal.is_authenticated() {
            Ok(Self(principal))
        } else {
            Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "error": "engaging or releasing the emergency stop requires an authenticated principal"
                })),
            )
                .into_response())
        }
    }
}

pub fn create_router(estop: Arc<EstopController>) -> Router {
    let state = GovernanceApiState { estop };

    Router::new()
        .route("/health", get(health_check))
        .route("/estop/status", get(get_estop_status))
        .route("/estop/engage", post(engage_estop))
        .route("/estop/release", post(release_estop))
        .route("/repair/diagnose", post(diagnose_failure))
        .with_state(state)
}

fn estop_error(error: PhoenixError) -> Response {
    let status = if matches!(error, PhoenixError::Invalid(_)) {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    };
    (status, Json(json!({ "error": error.public_message() }))).into_response()
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.governance.core",
        "version": env!("CARGO_PKG_VERSION")
    }))
    .into_response()
}

async fn get_estop_status(State(state): State<GovernanceApiState>) -> Response {
    match state.estop.status().await {
        Ok(status) => Json(json!(status)).into_response(),
        Err(error) => estop_error(error),
    }
}

async fn engage_estop(
    State(state): State<GovernanceApiState>,
    StopOperator(principal): StopOperator,
    Json(req): Json<EngageEstopRequest>,
) -> Response {
    let scope = req.scope.as_deref().unwrap_or(SCOPE_GLOBAL);
    let Some(reason) = req
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "an emergency stop needs a reason"})),
        )
            .into_response();
    };
    match state
        .estop
        .engage(scope, reason, &principal.id.to_string())
        .await
    {
        Ok(updated) => {
            tracing::warn!(
                operator = %principal.id,
                scope,
                "Emergency stop engaged via governance plugin"
            );
            Json(json!(updated)).into_response()
        }
        Err(error) => estop_error(error),
    }
}

async fn release_estop(
    State(state): State<GovernanceApiState>,
    StopOperator(principal): StopOperator,
    Json(req): Json<ReleaseEstopRequest>,
) -> Response {
    match state
        .estop
        .release(
            req.id.as_deref(),
            &principal.id.to_string(),
            req.note.as_deref(),
        )
        .await
    {
        Ok(Some(updated)) => {
            tracing::info!(
                operator = %principal.id,
                "Emergency stop released via governance plugin"
            );
            Json(json!(updated)).into_response()
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no emergency stop is holding"})),
        )
            .into_response(),
        Err(error) => estop_error(error),
    }
}

async fn diagnose_failure(Json(req): Json<DiagnoseRequest>) -> Response {
    let report = RepairDiagnostician::diagnose(&req.error_message);
    Json(json!(report)).into_response()
}
