use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_api_kernel::AppState;
use phoenix_core::PhoenixError;

/// Central mapping for the storage facade's `unavailable()` fallbacks: an
/// operation without a typed repository is *unimplemented*, not a server
/// fault. It must never surface as a 500 or be reported as an empty result.
fn error_response(error: PhoenixError) -> Response {
    if matches!(&error, PhoenixError::Unavailable(_)) {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({"detail": error.public_message(), "unimplemented": true})),
        )
            .into_response();
    }
    phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/memory/reminders",
            get(list_reminders).post(capture_reminder),
        )
        .route("/api/memory/procedures", get(recall_procedures))
        .route(
            "/api/memory/procedures/{id}/verdict",
            post(record_procedure_verdict),
        )
        .route(
            "/api/memory/utility",
            get(list_utility).post(record_utility),
        )
        .route("/api/memory/extraction/health", get(extraction_health))
        .route("/api/memory/beliefs/check", post(check_beliefs))
}

#[derive(Debug, Deserialize)]
pub struct BeliefRequest {
    pub claims: Vec<String>,
    pub ground_truth: Vec<String>,
}

async fn check_beliefs(
    State(_state): State<AppState>,
    Json(body): Json<BeliefRequest>,
) -> Response {
    let beliefs = phoenix_research::council::check_beliefs(&body.claims, &body.ground_truth);
    Json(json!({
        "data": beliefs
            .iter()
            .map(|belief| {
                json!({
                    "claim": belief.claim,
                    "status": belief.status.as_str(),
                    "evidence": belief.evidence,
                })
            })
            .collect::<Vec<_>>(),
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct ReminderRequest {
    pub intent: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub due_at: Option<String>,
    #[serde(default)]
    pub source_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UtilityRequest {
    pub memory_id: String,
    pub helpful: bool,
}

#[derive(Debug, Deserialize)]
pub struct VerdictRequest {
    pub success: bool,
}

#[derive(Debug, Deserialize)]
pub struct RecallQuery {
    pub task: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct UtilityQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

async fn list_reminders(
    State(state): State<AppState>,
    Query(_query): Query<UtilityQuery>,
) -> Response {
    let scope = "workspace".to_string();
    match state.store.list_prospective(&scope).await {
        Ok(rows) => Json(json!({
            "data": rows.iter().map(prospective_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => error_response(error),
    }
}

async fn capture_reminder(
    State(state): State<AppState>,
    Json(body): Json<ReminderRequest>,
) -> Response {
    let scope = body.scope.unwrap_or_else(|| "workspace".to_string());
    let source_id = body
        .source_id
        .unwrap_or_else(|| format!("intent:{}", body.intent.trim()));
    match state
        .store
        .capture_reminder(&scope, &body.intent, body.due_at.as_deref(), &source_id)
        .await
    {
        Ok((row, existed)) => {
            let status = if existed {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            (
                status,
                Json(json!({"data": prospective_json(&row), "existing": existed})),
            )
                .into_response()
        }
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

async fn recall_procedures(
    State(state): State<AppState>,
    Query(query): Query<RecallQuery>,
) -> Response {
    let scope = query.scope.unwrap_or_else(|| "workspace".to_string());
    match state
        .store
        .recall_procedures(&scope, &query.task, query.limit.unwrap_or(10))
        .await
    {
        Ok(rows) => Json(json!({
            "data": rows.iter().map(procedural_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => error_response(error),
    }
}

async fn record_procedure_verdict(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<VerdictRequest>,
) -> Response {
    match state
        .store
        .record_procedure_verdict(&id, body.success)
        .await
    {
        Ok(true) => Json(json!({"updated": true})).into_response(),
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "procedure not found"),
        Err(error) => error_response(error),
    }
}

async fn list_utility(
    State(state): State<AppState>,
    Query(query): Query<UtilityQuery>,
) -> Response {
    match state
        .store
        .list_memory_utility(query.limit.unwrap_or(100))
        .await
    {
        Ok(rows) => Json(json!({
            "data": rows
                .iter()
                .map(|row| {
                    json!({
                        "memory_id": row.memory_id,
                        "hits": row.hits,
                        "helpful": row.helpful,
                        "unhelpful": row.unhelpful,
                        "score": row.score(),
                        "updated_at": row.updated_at,
                    })
                })
                .collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => error_response(error),
    }
}

async fn record_utility(
    State(state): State<AppState>,
    Json(body): Json<UtilityRequest>,
) -> Response {
    match state
        .store
        .record_memory_utility(&body.memory_id, body.helpful)
        .await
    {
        Ok(row) => Json(json!({
            "data": json!({
                "memory_id": row.memory_id,
                "hits": row.hits,
                "helpful": row.helpful,
                "unhelpful": row.unhelpful,
                "score": row.score(),
            }),
        }))
        .into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

async fn extraction_health(State(state): State<AppState>) -> Response {
    let scope = "workspace".to_string();
    match state.store.get_extraction_health(&scope).await {
        Ok(Some(health)) => Json(json!({
            "scope": health.scope,
            "status": health.status,
            "source": health.source,
            "model": health.model,
            "captured": health.captured,
            "rejected": health.rejected,
            "last_at": health.last_at,
        }))
        .into_response(),
        // No health row means the counters were never observed. Returning 0
        // would claim a measured zero; null is the honest representation.
        Ok(None) => Json(json!({
            "scope": scope,
            "status": "unknown",
            "source": Value::Null,
            "model": Value::Null,
            "captured": Value::Null,
            "rejected": Value::Null,
            "last_at": Value::Null,
        }))
        .into_response(),
        Err(error) => error_response(error),
    }
}

fn prospective_json(row: &phoenix_storage_surrealdb::cognitive::ProspectiveRow) -> Value {
    json!({
        "id": row.id,
        "scope": row.scope,
        "intent": row.intent,
        "state": row.state,
        "trigger": row.trigger,
        "due_at": row.due_at,
        "created_at": row.created_at,
        "completed_at": row.completed_at,
    })
}

fn procedural_json(row: &phoenix_storage_surrealdb::cognitive::ProceduralRow) -> Value {
    json!({
        "id": row.id,
        "scope": row.scope,
        "skill_id": row.skill_id,
        "title": row.title,
        "steps": row.steps,
        "success_count": row.success_count,
        "failure_count": row.failure_count,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unimplemented_facade_operation_is_501_not_500() {
        let response = error_response(PhoenixError::Unavailable("get_extraction_health".into()));
        assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
    }
}
