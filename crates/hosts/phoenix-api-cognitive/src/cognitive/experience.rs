use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_storage_surrealdb::epistemic::{experience_is_applicable, ExperienceRow};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_api_kernel::{AppState, ScopedAppState};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/experience",
            get(list_experiences).post(add_experience),
        )
        .route("/api/experience/{id}/outcome", post(record_outcome))
        .route("/api/experience/retire", post(retire_experiences))
}

#[derive(Debug, Deserialize)]
pub struct ExperienceQuery {
    scope: Option<String>,
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct NewExperience {
    pub scope: String,
    pub situation: String,
    pub action: String,
    pub outcome: String,
    #[serde(default)]
    pub min_evidence: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct OutcomeRequest {
    pub success: bool,
    #[serde(default)]
    pub evidence: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct RetireRequest {
    pub scope: String,
}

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
        Err(error) => phoenix_api_kernel::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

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
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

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
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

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
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

fn api_invalid(message: &str) -> Response {
    phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, message.to_string())
}
