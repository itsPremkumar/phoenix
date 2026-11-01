//! Axum HTTP Router for `phoenix.proactive.core` Plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.proactive.core/v1/*`.

use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{Duration, Utc};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::inbox::{SuggestionCard, SuggestionInbox};
use crate::mandate::{AutonomyLevel, OperatorMandate};

#[derive(Clone)]
pub struct ProactiveApiState {
    pub inbox: Arc<SuggestionInbox>,
}

#[derive(Deserialize)]
pub struct SnoozeRequest {
    pub minutes: i64,
}

#[derive(Deserialize)]
pub struct MandateEvalRequest {
    pub mandate: OperatorMandate,
    pub action_kind: String,
    pub requested_level: AutonomyLevel,
}

pub fn create_router(inbox: Arc<SuggestionInbox>) -> Router {
    let state = ProactiveApiState { inbox };

    Router::new()
        .route("/inbox", get(list_inbox).post(create_suggestion))
        .route("/inbox/{id}/approve", post(approve_suggestion))
        .route("/inbox/{id}/reject", post(reject_suggestion))
        .route("/inbox/{id}/snooze", post(snooze_suggestion))
        .route("/mandates/evaluate", post(evaluate_mandate))
        .with_state(state)
}

async fn list_inbox(State(state): State<ProactiveApiState>) -> Response {
    let cards = state.inbox.list_pending().await;
    Json(json!(cards)).into_response()
}

async fn create_suggestion(
    State(state): State<ProactiveApiState>,
    Json(card): Json<SuggestionCard>,
) -> Response {
    state.inbox.push(card).await;
    Json(json!({ "status": "created" })).into_response()
}

async fn approve_suggestion(
    State(state): State<ProactiveApiState>,
    Path(id): Path<String>,
) -> Response {
    match state.inbox.approve(&id).await {
        Ok(card) => Json(json!(card)).into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn reject_suggestion(
    State(state): State<ProactiveApiState>,
    Path(id): Path<String>,
) -> Response {
    match state.inbox.reject(&id).await {
        Ok(()) => Json(json!({ "status": "rejected" })).into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn snooze_suggestion(
    State(state): State<ProactiveApiState>,
    Path(id): Path<String>,
    Json(req): Json<SnoozeRequest>,
) -> Response {
    let until = Utc::now() + Duration::minutes(req.minutes.max(1));
    match state.inbox.snooze(&id, until).await {
        Ok(()) => Json(json!({ "snoozed_until": until })).into_response(),
        Err(err) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn evaluate_mandate(
    Json(req): Json<MandateEvalRequest>,
) -> Response {
    match req.mandate.authorizes(&req.action_kind, req.requested_level) {
        Ok(()) => Json(json!({ "authorized": true })).into_response(),
        Err(reason) => (
            StatusCode::FORBIDDEN,
            Json(json!({ "authorized": false, "reason": reason })),
        )
            .into_response(),
    }
}
