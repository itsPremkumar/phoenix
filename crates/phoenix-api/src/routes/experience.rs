//! The experience routes.
//!
//! An experience is the advice the memory holds: what to do in a situation,
//! backed by the runs that went well with it. The gate is evidence, not the
//! operator's optimism: a new experience starts gated, and the surface reports
//! `applicable` from the stored counts, so one lucky run never reads as a rule.
//! A retire pass is an operator action, not an automatic death, and a retired
//! experience keeps its history.

use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_storage_surrealdb::epistemic::{experience_is_applicable, ExperienceRow};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{AppState, ScopedAppState};

/// The experience routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/experience",
            get(list_experiences).post(add_experience),
        )
        .route("/api/experience/{id}/outcome", post(record_outcome))
        .route("/api/experience/retire", post(retire_experiences))
}

/// The query for the experience list.
#[derive(Debug, Deserialize)]
pub struct ExperienceQuery {
    /// The scope to read, or none for the whole library.
    scope: Option<String>,
    /// The maximum number of experiences to return.
    limit: Option<usize>,
}

/// The body of a new experience.
#[derive(Debug, Deserialize)]
pub struct NewExperience {
    /// The scope the experience belongs to.
    pub scope: String,
    /// The situation the experience applies to.
    pub situation: String,
    /// What was done.
    pub action: String,
    /// What happened.
    pub outcome: String,
    /// The evidence the experience needs before it may be applied.
    #[serde(default)]
    pub min_evidence: Option<i64>,
}

/// The body of a recorded outcome.
#[derive(Debug, Deserialize)]
pub struct OutcomeRequest {
    /// Whether applying the experience worked.
    pub success: bool,
    /// The run that is the new evidence, when it is known.
    #[serde(default)]
    pub evidence: Option<String>,
}

/// The body of a retire pass.
#[derive(Debug, Deserialize)]
pub struct RetireRequest {
    /// The scope whose weak experiences are retired.
    pub scope: String,
}

/// The JSON shape of one experience.
pub fn experience_json(experience: &ExperienceRow) -> Value {
    json!({
        "id": experience.id,
        "scope": experience.scope,
        "situation": experience.situation,
        "action": experience.action,
        "outcome": experience.outcome,
        "evidence": experience.evidence,
        "success_count": experience.success_count,
        "failure_count": experience.failure_count,
        "min_evidence": experience.min_evidence,
        "enabled": experience.enabled,
        "applicable": experience_is_applicable(experience),
        "created_at": experience.created_at,
        "updated_at": experience.updated_at,
        "last_used_at": experience.last_used_at,
    })
}

/// The experience library, by scope or across the scopes.
async fn list_experiences(
    ScopedAppState(state): ScopedAppState,
    Query(query): Query<ExperienceQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let repository = state.memory.repository();
    let listed = match &query.scope {
        Some(scope) => repository.list_experiences(scope.trim(), limit).await,
        None => repository.list_all_experiences(limit).await,
    };
    match listed {
        Ok(experiences) => Json(json!({
            "data": experiences.iter().map(experience_json).collect::<Vec<_>>(),
            "applicable_note": "applicable means the operator's toggle is on and the stored successes meet the stored gate",
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Record a new experience. It starts with no evidence and no successes, so it is
/// not applicable until the gate is met.
async fn add_experience(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<NewExperience>,
) -> Response {
    if body.situation.trim().is_empty() || body.action.trim().is_empty() {
        return api_invalid("an experience needs a situation and an action");
    }
    if body.outcome.trim().is_empty() {
        return api_invalid("an experience needs the outcome the evidence points at");
    }
    if body.scope.trim().is_empty() {
        return api_invalid("an experience belongs to a scope");
    }
    let min_evidence = body.min_evidence.unwrap_or(1).max(1);
    let row = ExperienceRow {
        id: uuid::Uuid::new_v4().to_string(),
        scope: body.scope.trim().to_string(),
        situation: body.situation.trim().to_string(),
        action: body.action.trim().to_string(),
        outcome: body.outcome.trim().to_string(),
        evidence: Vec::new(),
        success_count: 0,
        failure_count: 0,
        min_evidence,
        enabled: true,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: chrono::Utc::now().to_rfc3339(),
        last_used_at: None,
    };
    let id = row.id.clone();
    match state.memory.repository().insert_experience(&row).await {
        Ok(()) => Json(json!({"id": id, "applicable": false})).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Record the outcome of applying an experience: the counts and the evidence move,
/// and the gate is read from the stored counts, never assumed.
async fn record_outcome(
    ScopedAppState(state): ScopedAppState,
    Path(id): Path<String>,
    Json(body): Json<OutcomeRequest>,
) -> Response {
    match state
        .memory
        .repository()
        .record_experience_outcome(id.trim(), body.success, body.evidence.as_deref())
        .await
    {
        Ok(exists) => {
            if !exists {
                return api_invalid(&format!("the experience `{}` is not known", id.trim()));
            }
            Json(json!({"ok": true})).into_response()
        }
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Retire the experiences of a scope that no longer have the evidence to be
/// applied. They keep their history; they only stop giving advice.
async fn retire_experiences(
    ScopedAppState(state): ScopedAppState,
    Json(body): Json<RetireRequest>,
) -> Response {
    if body.scope.trim().is_empty() {
        return api_invalid("a retire pass belongs to a scope");
    }
    match state
        .memory
        .repository()
        .retire_weak_experiences(body.scope.trim())
        .await
    {
        Ok(retired) => Json(json!({"retired": retired})).into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// An invalid request answers 400 with the reason, so a caller can fix the call.
fn api_invalid(message: &str) -> Response {
    crate::api_error(StatusCode::BAD_REQUEST, message.to_string())
}
