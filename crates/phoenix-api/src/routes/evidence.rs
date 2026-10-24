//! The evidence routes: the action ledger.
//!
//! Alpha separates "what did you do" (evidence records) from "what are you about to
//! do" (candidates) and pairs intents with receipts. Phoenix already writes all three
//! planes durably — tool invocations, pending approvals and side effects — so these
//! routes project them into the evidence shape without a second store.

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

#[derive(Deserialize)]
struct RunQuery {
    run_id: Option<String>,
    limit: Option<usize>,
}

/// The evidence routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/evidence/records", get(records))
        .route("/api/evidence/candidates", get(candidates))
        .route("/api/action-ledger/intents", get(intents))
        .route("/api/action-ledger/receipts", get(receipts))
}

fn clamp_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(100).clamp(1, 500)
}

fn error_response(message: String) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({"error": message})),
    )
        .into_response()
}

/// Completed tool invocations: the durable record of what ran.
async fn records(State(state): State<AppState>, Query(query): Query<RunQuery>) -> Response {
    let limit = clamp_limit(query.limit);
    let Some(run_id) = query.run_id.as_deref() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "run_id is required; evidence is run-scoped"})),
        )
            .into_response();
    };
    let parsed: Result<phoenix_core::RunId, _> = run_id.parse();
    let Ok(run_id) = parsed else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "run_id is not a valid run id"})),
        )
            .into_response();
    };
    match state.store.list_tool_invocations(run_id).await {
        Ok(invocations) => {
            let rows: Vec<Value> = invocations
                .iter()
                .take(limit)
                .map(|invocation| {
                    json!({
                        "id": invocation.id,
                        "run_id": invocation.run_id,
                        "call_id": invocation.call_id,
                        "tool": invocation.tool,
                        "status": invocation.status,
                        "started_at": invocation.started_at,
                        "finished_at": invocation.finished_at,
                    })
                })
                .collect();
            Json(json!({"records": rows, "count": rows.len()})).into_response()
        }
        Err(error) => error_response(error.to_string()),
    }
}

/// Pending approvals: the actions awaiting a human decision.
async fn candidates(State(state): State<AppState>, Query(query): Query<RunQuery>) -> Response {
    let limit = clamp_limit(query.limit);
    match state.store.list_pending_approvals(limit).await {
        Ok(approvals) => {
            let rows: Vec<Value> = approvals
                .iter()
                .filter(|approval| {
                    query
                        .run_id
                        .as_deref()
                        .is_none_or(|run_id| approval.run_id == run_id)
                })
                .map(|approval| {
                    json!({
                        "id": approval.id,
                        "run_id": approval.run_id,
                        "tool": approval.tool,
                        "call_id": approval.call_id,
                        "risk": approval.risk,
                        "state": approval.state,
                        "expires_at": approval.expires_at,
                        "created_at": approval.created_at,
                    })
                })
                .collect();
            Json(json!({"candidates": rows, "count": rows.len()})).into_response()
        }
        Err(error) => error_response(error.to_string()),
    }
}

/// Side effects that have not been reconciled: the intent plane.
async fn intents(State(state): State<AppState>, Query(query): Query<RunQuery>) -> Response {
    let limit = clamp_limit(query.limit);
    match state.store.list_unaccounted_side_effects(limit).await {
        Ok(effects) => {
            let rows: Vec<Value> = effects
                .iter()
                .map(|effect| {
                    json!({
                        "id": effect.id,
                        "call_id": effect.call_id,
                        "run_id": effect.run_id,
                        "level": effect.level,
                        "tool": effect.tool,
                        "status": effect.status,
                        "created_at": effect.created_at,
                    })
                })
                .collect();
            Json(json!({"intents": rows, "count": rows.len()})).into_response()
        }
        Err(error) => error_response(error.to_string()),
    }
}

/// Reconciled side effects: the receipt plane.
async fn receipts(State(state): State<AppState>, Query(query): Query<RunQuery>) -> Response {
    let limit = clamp_limit(query.limit);
    let effects = match state.store.list_unaccounted_side_effects(limit).await {
        Ok(effects) => effects,
        Err(error) => return error_response(error.to_string()),
    };
    let rows: Vec<Value> = effects
        .iter()
        .filter(|effect| effect.status == "reconciled" && effect.reconciled_at.is_some())
        .filter(|effect| {
            query
                .run_id
                .as_deref()
                .is_none_or(|run_id| effect.run_id.as_deref() == Some(run_id))
        })
        .map(|effect| {
            json!({
                "id": effect.id,
                "call_id": effect.call_id,
                "run_id": effect.run_id,
                "level": effect.level,
                "tool": effect.tool,
                "status": effect.status,
                "reconciled_at": effect.reconciled_at,
            })
        })
        .collect();
    Json(json!({"receipts": rows, "count": rows.len()})).into_response()
}
