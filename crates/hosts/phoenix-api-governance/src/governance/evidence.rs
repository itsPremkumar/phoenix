use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_api_kernel::AppState;

#[derive(Deserialize)]
struct RunQuery {
    run_id: Option<String>,
    limit: Option<usize>,
}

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

async fn receipts(State(state): State<AppState>, Query(query): Query<RunQuery>) -> Response {
    let limit = clamp_limit(query.limit);
    // Receipts are reconciled effects. The old code queried *unaccounted*
    // effects (status pending/unknown) and then filtered for "reconciled", a
    // contradiction that made this endpoint permanently empty. Query all
    // effects for the run instead (run-scoped, like the other evidence reads).
    let Some(raw_run_id) = query.run_id.as_deref() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "run_id is required; receipts are run-scoped"})),
        )
            .into_response();
    };
    let Ok(run_id) = raw_run_id.parse::<phoenix_core::RunId>() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "run_id is not a valid run id"})),
        )
            .into_response();
    };
    let effects = match state.store.list_run_side_effects(run_id, limit).await {
        Ok(effects) => effects,
        Err(error) => return error_response(error.to_string()),
    };
    let rows: Vec<Value> = effects
        .iter()
        .filter(|effect| effect.status == "reconciled" && effect.reconciled_at.is_some())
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
