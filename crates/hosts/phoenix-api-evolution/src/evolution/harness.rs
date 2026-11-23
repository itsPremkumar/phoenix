use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/harness/config", get(get_config))
        .route("/api/harness/runs", get(list_runs))
        .route("/api/harness/runs/{run_id}", get(get_run))
        .route(
            "/api/harness/runs/{run_id}/selections",
            get(list_selections),
        )
        .route("/api/harness/lessons", get(list_lessons))
}

#[derive(Debug, Default, Deserialize)]
pub struct RunQuery {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize)]
pub struct LessonQuery {
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
}

async fn get_config(State(state): State<AppState>) -> Response {
    Json(json!({
        "harness": state.config.harness,
        "surfaces": ["phoenix", "opencode", "codex"],
        "budget": {
            "rollouts_per_mode": "4k",
            "sessions_per_mode": "3k",
        },
    }))
    .into_response()
}

async fn list_runs(State(state): State<AppState>, Query(query): Query<RunQuery>) -> Response {
    let limit = query.limit.unwrap_or(50).min(500);
    match state
        .store
        .list_harness_runs(query.task_id.as_deref(), query.mode.as_deref(), limit)
        .await
    {
        Ok(rows) => Json(json!({
            "runs": rows
                .iter()
                .map(|row| json!({
                    "id": row.id,
                    "task_id": row.task_id,
                    "domain": row.domain,
                    "mode": row.mode,
                    "k": row.k,
                    "namespace": row.namespace,
                    "status": row.status,
                    "ledger": row.ledger_json.as_deref().and_then(|body| serde_json::from_str::<Value>(body).ok()),
                    "created_at": row.created_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

async fn get_run(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    match state.store.get_harness_run(&run_id).await {
        Ok(Some(row)) => Json(json!({
            "id": row.id,
            "task_id": row.task_id,
            "domain": row.domain,
            "mode": row.mode,
            "k": row.k,
            "namespace": row.namespace,
            "status": row.status,
            "ledger": row.ledger_json.as_deref().and_then(|body| serde_json::from_str::<Value>(body).ok()),
            "record": row.record_json.as_deref().and_then(|body| serde_json::from_str::<Value>(body).ok()),
            "created_at": row.created_at,
        }))
        .into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("there is no harness run {run_id:?}") })),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

async fn list_selections(State(state): State<AppState>, Path(run_id): Path<String>) -> Response {
    match state.store.list_harness_selections(&run_id).await {
        Ok(rows) => Json(json!({
            "selections": rows
                .iter()
                .map(|row| json!({
                    "id": row.id,
                    "task_id": row.task_id,
                    "mode": row.mode,
                    "chosen_label": row.chosen_label,
                    "chosen_run_id": row.chosen_run_id,
                    "chosen_is_base": row.chosen_is_base,
                    "why": row.why,
                    "experience": row.experience_json.as_deref().and_then(|body| serde_json::from_str::<Value>(body).ok()),
                    "created_at": row.created_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}

async fn list_lessons(State(state): State<AppState>, Query(query): Query<LessonQuery>) -> Response {
    let domain = query
        .domain
        .clone()
        .unwrap_or_else(|| "default".to_string());
    let mode = query.mode.clone().unwrap_or_else(|| "agg".to_string());
    match state.store.list_harness_lessons(&domain, &mode).await {
        Ok(rows) => Json(json!({
            "domain": domain,
            "mode": mode,
            "lessons": rows
                .iter()
                .map(|row| json!({
                    "id": row.id,
                    "task_id": row.task_id,
                    "cue": row.cue,
                    "lesson": row.lesson,
                    "evidence": row.evidence,
                    "confidence": row.confidence,
                    "harness": row.harness_json.as_deref().and_then(|body| serde_json::from_str::<Value>(body).ok()),
                    "created_at": row.created_at,
                }))
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": error.to_string() })),
        )
            .into_response(),
    }
}
