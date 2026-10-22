//! The memory engines: reminders, procedures, utility and extraction health.
//!
//! These are the parts of the memory system that learn: a memory that was marked helpful
//! is offered first, a procedure that worked is one the loop can try again, a reminder is
//! captured once and only once, and the operator can see whether the automatic capture is
//! healthy.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The memory engine routes.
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
        // The agent-memory subsystem owns `/api/memory/beliefs`; this is the narrower
        // automatic-capture report the memory engines keep.
        .route("/api/memory/extraction/health", get(extraction_health))
        // The agent-memory subsystem owns `/api/memory/beliefs`, where a belief is
        // claimed and listed. This is a different operation with a different answer:
        // it checks a set of claims against a ground truth and says which ones the
        // evidence covers. It lives under its own path so the two do not collide.
        .route("/api/memory/beliefs/check", post(check_beliefs))
}

/// The body of a belief check.
#[derive(Debug, Deserialize)]
pub struct BeliefRequest {
    /// The claims to check.
    pub claims: Vec<String>,
    /// The ground truth the claims are checked against.
    pub ground_truth: Vec<String>,
}

/// Check claims against a ground truth.
///
/// A claim the ground truth does not cover is `unknown`: the check never turns silence
/// into a verdict.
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

/// The body of a reminder capture.
#[derive(Debug, Deserialize)]
pub struct ReminderRequest {
    /// What the user asked to be reminded of.
    pub intent: String,
    /// The scope the reminder belongs to.
    #[serde(default)]
    pub scope: Option<String>,
    /// When the reminder is due.
    #[serde(default)]
    pub due_at: Option<String>,
    /// The idempotent source of the request.
    #[serde(default)]
    pub source_id: Option<String>,
}

/// The body of a utility record.
#[derive(Debug, Deserialize)]
pub struct UtilityRequest {
    /// The memory the utility belongs to.
    pub memory_id: String,
    /// Whether the memory helped.
    pub helpful: bool,
}

/// The body of a procedure verdict.
#[derive(Debug, Deserialize)]
pub struct VerdictRequest {
    /// Whether the procedure worked.
    pub success: bool,
}

/// The query for the recall.
#[derive(Debug, Deserialize)]
pub struct RecallQuery {
    /// The task the procedures are recalled for.
    pub task: String,
    /// The scope the procedures belong to.
    #[serde(default)]
    pub scope: Option<String>,
    /// The maximum number of procedures to return.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The query for the utility list.
#[derive(Debug, Deserialize)]
pub struct UtilityQuery {
    /// The maximum number of records to return.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The reminders that are waiting.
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
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Capture a reminder.
async fn capture_reminder(
    State(state): State<AppState>,
    Json(body): Json<ReminderRequest>,
) -> Response {
    let scope = body.scope.unwrap_or_else(|| "workspace".to_string());
    let source_id = body.source_id.unwrap_or_else(|| {
        // Without an explicit source the intent itself is the source, so the same request
        // is not captured twice.
        format!("intent:{}", body.intent.trim())
    });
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
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// Recall the procedures that match a task.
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
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Record the verdict of a procedure.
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
        Ok(false) => crate::api_error(StatusCode::NOT_FOUND, "procedure not found"),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The utility of the memories.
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
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Record that a memory was retrieved and whether it helped.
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
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// The state of the automatic capture.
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
        // A store that has never captured anything reports `unknown`, not `healthy`.
        Ok(None) => Json(json!({
            "scope": scope,
            "status": "unknown",
            "source": Value::Null,
            "model": Value::Null,
            "captured": 0,
            "rejected": 0,
            "last_at": Value::Null,
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The JSON shape of a prospective memory.
fn prospective_json(row: &phoenix_storage::cognitive::ProspectiveRow) -> Value {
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

/// The JSON shape of a procedural memory.
fn procedural_json(row: &phoenix_storage::cognitive::ProceduralRow) -> Value {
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
