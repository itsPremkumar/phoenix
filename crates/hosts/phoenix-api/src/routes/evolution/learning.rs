//! The learning routes: the feedback ledger, the decision cache and the belief store.
//!
//! These three answer the same question from three directions: **what has this runtime
//! learned?** The ledger records what happened, the cache remembers what was already
//! computed, and the belief store holds what the agent takes to be true.
//!
//! None of them changes anything on its own. The ledger is evidence for the
//! self-evolution subsystem, and the promotion gate still decides.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use phoenix_memory::epistemics::Confidence;
use phoenix_storage_surrealdb::FeedbackKind;

use crate::AppState;

/// The learning routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/feedback", get(list_feedback).post(record_feedback))
        .route("/api/feedback/stats", get(feedback_stats))
        .route("/api/feedback/opportunities", get(feedback_opportunities))
        .route("/api/decisions", get(list_decisions))
        .route("/api/decisions/clear", post(clear_decisions))
        .route("/api/epistemic/beliefs", get(list_beliefs))
        .route("/api/epistemic/beliefs/{key}", post(touch_belief))
        .route("/api/epistemic/contradictions", get(list_contradictions))
}

/// The query of `GET /api/feedback`.
#[derive(Debug, Deserialize)]
pub struct FeedbackQuery {
    /// `tool_exec`, `user_correction`, `provider_error` or `self_heal`.
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The body of `POST /api/feedback`.
#[derive(Debug, Deserialize)]
pub struct RecordFeedback {
    pub kind: String,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub success: Option<bool>,
    #[serde(default)]
    pub error_kind: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
}

/// The query of `GET /api/epistemic/beliefs`.
#[derive(Debug, Deserialize)]
pub struct BeliefsQuery {
    /// `verified`, `inferred`, `uncertain` or `contradicted`.
    #[serde(default)]
    pub confidence: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The ledger.
async fn list_feedback(
    State(state): State<AppState>,
    Query(query): Query<FeedbackQuery>,
) -> Response {
    let events = match state
        .learning()
        .list_feedback(query.kind.as_deref(), query.limit.unwrap_or(200))
        .await
    {
        Ok(events) => events,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    Json(json!({
        "events": events.iter().map(|event| json!({
            "id": event.id,
            "kind": event.kind,
            "tool": event.tool,
            "success": event.success,
            "error_kind": event.error_kind,
            "message": event.message,
            "run_id": event.run_id,
            "thread_id": event.thread_id,
            "created_at": event.created_at,
        })).collect::<Vec<_>>(),
        "count": events.len(),
    }))
    .into_response()
}

/// Record a ledger entry.
async fn record_feedback(
    State(state): State<AppState>,
    Json(body): Json<RecordFeedback>,
) -> Response {
    let Some(kind) = FeedbackKind::parse(&body.kind) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": format!("{:?} is not a feedback kind", body.kind)})),
        )
            .into_response();
    };
    match state
        .learning()
        .record_feedback(
            kind,
            body.tool.as_deref(),
            body.success,
            body.error_kind.as_deref(),
            body.message.as_deref(),
            body.run_id.as_deref(),
            body.thread_id.as_deref(),
            None,
        )
        .await
    {
        Ok(event) => (StatusCode::CREATED, Json(json!({"id": event.id}))).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// The counts.
async fn feedback_stats(State(state): State<AppState>) -> Response {
    match state.learning().feedback_stats(30).await {
        Ok(stats) => Json(json!({
            "window_days": 30,
            "tool_executions": stats.tool_executions,
            "tool_failures": stats.tool_failures,
            "tool_failure_rate": stats.tool_failure_rate(),
            "user_corrections": stats.user_corrections,
            "provider_errors": stats.provider_errors,
            "self_heals": stats.self_heals,
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// The patterns the evolution subsystem should look at.
async fn feedback_opportunities(State(state): State<AppState>) -> Response {
    match state.learning().feedback_opportunities(30).await {
        Ok(opportunities) => Json(json!({
            "opportunities": opportunities.iter().map(|opportunity| json!({
                "kind": opportunity.kind,
                "subject": opportunity.subject,
                "detail": opportunity.detail,
                "evidence": opportunity.evidence,
                "confidence": opportunity.confidence,
            })).collect::<Vec<_>>(),
            "count": opportunities.len(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// The stored decisions.
async fn list_decisions(State(state): State<AppState>) -> Response {
    match state.learning().list_decisions(200).await {
        Ok(decisions) => Json(json!({
            // The decisions store has no operator-facing mode or capacity knobs
            // in this configuration; the fields stay in the contract as null.
            "mode": serde_json::Value::Null,
            "capacity": serde_json::Value::Null,
            "decisions": decisions.iter().map(|decision| json!({
                "digest": decision.digest,
                "tool": decision.tool,
                "canonical": decision.canonical,
                "is_error": decision.is_error,
                "saved_tokens": decision.saved_tokens,
                "recorded_at": decision.recorded_at,
            })).collect::<Vec<_>>(),
            "count": decisions.len(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// Forget the stored decisions.
async fn clear_decisions(State(state): State<AppState>) -> Response {
    match state.learning().clear_decisions().await {
        Ok(removed) => Json(json!({"removed": removed})).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// The beliefs.
async fn list_beliefs(
    State(state): State<AppState>,
    Query(query): Query<BeliefsQuery>,
) -> Response {
    match state
        .learning()
        .list_stored_beliefs(query.confidence.as_deref(), query.limit.unwrap_or(200))
        .await
    {
        Ok(beliefs) => Json(json!({
            "beliefs": beliefs.iter().map(|belief| json!({
                "key": belief.key,
                "value": belief.value,
                "confidence": belief.confidence,
                "origin": belief.origin,
                "recorded_at": belief.recorded_at,
                "last_verified": belief.last_verified,
                "hits": belief.hits,
                "last_used": belief.last_used,
                "notes": belief.notes,
            })).collect::<Vec<_>>(),
            "count": beliefs.len(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// Record that a belief was recalled.
async fn touch_belief(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    match state.learning().touch_belief(&key).await {
        Ok(true) => Json(json!({"key": key, "touched": true})).into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "no such belief"})),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

/// The contradicted beliefs.
async fn list_contradictions(State(state): State<AppState>) -> Response {
    let contradicted = Confidence::Contradicted.as_str();
    match state
        .learning()
        .list_stored_beliefs(Some(contradicted), 200)
        .await
    {
        Ok(beliefs) => Json(json!({
            "contradictions": beliefs.iter().map(|belief| json!({
                "key": belief.key,
                "value": belief.value,
                "origin": belief.origin,
                "notes": belief.notes,
            })).collect::<Vec<_>>(),
            "count": beliefs.len(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}
