//! Axum HTTP Router for `phoenix.superagent` Plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.superagent/v1/*`.

use axum::http::StatusCode;
use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::api::routes::{SuperagentPanelApi, UpdatePolicyRequest};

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
        .route("/tickets/{id}/retry", post(retry_ticket))
        .route("/tickets/{id}/abort", post(abort_ticket))
        .with_state(state)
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
