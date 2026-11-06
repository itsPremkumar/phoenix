//! Axum HTTP Router for `phoenix.superagent` Plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.superagent/v1/*`.

use axum::http::StatusCode;
use axum::{
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::api::routes::{
    ApprovalRequest, PanelApiError, PromotionQuery, ShadowAuditsQuery, SuperagentPanelApi,
    TicketsQuery, UpdatePolicyRequest,
};

#[derive(Clone)]
pub struct SuperagentRouterState {
    pub api: Arc<SuperagentPanelApi>,
}

#[derive(Deserialize)]
pub struct AbortTicketRequest {
    pub reason: String,
}

pub fn create_router(api: Arc<SuperagentPanelApi>) -> Router {
    let state = SuperagentRouterState { api };

    Router::new()
        .route("/overview", get(get_overview))
        .route("/execution", get(get_execution))
        .route(
            "/eval/policy",
            get(get_eval_policy).post(update_eval_policy),
        )
        .route("/prompts", get(get_prompts))
        .route("/sources", get(get_sources))
        .route("/tickets", get(list_tickets))
        .route("/tickets/{id}/approval", post(post_approval))
        .route("/tickets/{id}/retry", post(retry_ticket))
        .route("/tickets/{id}/abort", post(abort_ticket))
        .route("/shadow-audits", get(list_shadow_audits))
        .route("/promotion", get(get_promotion))
        .with_state(state)
}

/// Render a panel-API result, mapping the A7 refusal conventions to their
/// status codes (unknown ticket → 404, wrong stage/state → 409) over the
/// file's `{"error": ...}` payload convention.
async fn panel_result(result: Result<Value, PanelApiError>) -> Response {
    match result {
        Ok(data) => Json(data).into_response(),
        Err(err) => render_panel_error(err).await,
    }
}

/// Render one [`PanelApiError`] as its HTTP response: the status reflects the
/// refusal kind and the body is the file's `{"error": ...}` payload.
pub(crate) async fn render_panel_error(err: PanelApiError) -> Response {
    let status = match err {
        PanelApiError::NotFound(_) => StatusCode::NOT_FOUND,
        PanelApiError::Conflict(_) => StatusCode::CONFLICT,
        PanelApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": err.to_string() }))).into_response()
}

async fn get_overview(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_overview().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_execution(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_execution().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_eval_policy(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_eval_policy().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn update_eval_policy(
    State(state): State<SuperagentRouterState>,
    Json(req): Json<UpdatePolicyRequest>,
) -> Response {
    match state.api.update_eval_policy(req).await {
        Ok(()) => Json(json!({ "status": "policy_updated" })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_prompts(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_prompts().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_sources(State(state): State<SuperagentRouterState>) -> Response {
    match state.api.get_sources().await {
        Ok(data) => Json(data).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

/// `GET /tickets?stage=person/approval` — the tickets tab with its
/// effective-stage filter (A7 approvals select pending decision rows).
async fn list_tickets(
    State(state): State<SuperagentRouterState>,
    Query(query): Query<TicketsQuery>,
) -> Response {
    panel_result(state.api.list_tickets(query).await).await
}

/// `POST /tickets/{id}/approval` — record a person's durable approval
/// decision (A7). Unknown ticket → 404; not `person/approval` → 409.
async fn post_approval(
    State(state): State<SuperagentRouterState>,
    Path(id): Path<String>,
    Json(req): Json<ApprovalRequest>,
) -> Response {
    panel_result(state.api.post_approval(&id, req).await).await
}

/// `GET /shadow-audits` — the paged would-have-done feed (A5).
async fn list_shadow_audits(
    State(state): State<SuperagentRouterState>,
    Query(query): Query<ShadowAuditsQuery>,
) -> Response {
    panel_result(state.api.get_shadow_audits(query).await).await
}

/// `GET /promotion` — per-rule promotion cards computed from the persisted
/// shadow audits (A5), under the operator's thresholds.
async fn get_promotion(
    State(state): State<SuperagentRouterState>,
    Query(query): Query<PromotionQuery>,
) -> Response {
    panel_result(state.api.get_promotion(query).await).await
}

async fn retry_ticket(
    State(state): State<SuperagentRouterState>,
    Path(id): Path<String>,
) -> Response {
    match state.api.retry_ticket(&id).await {
        Ok(()) => Json(json!({ "status": "retrying", "ticket_id": id })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn abort_ticket(
    State(state): State<SuperagentRouterState>,
    Path(id): Path<String>,
    Json(req): Json<AbortTicketRequest>,
) -> Response {
    match state.api.abort_ticket(&id, &req.reason).await {
        Ok(()) => Json(json!({ "status": "aborted", "ticket_id": id })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}
