//! Operator review routes for versioned reusable skills.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use phoenix_identity::{Action, Permission, Principal, Resource};
use serde::Deserialize;
use serde_json::json;

use crate::{phoenix_error, AppState};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/skills", get(list_active_skills))
        .route("/api/skills/{name}/revisions", get(list_revisions))
        .route("/api/skills/{name}/rollback", post(rollback_skill))
        .route(
            "/api/skills/proposals",
            get(list_proposals).post(create_proposal),
        )
        .route("/api/skills/proposals/{id}/review", post(review_proposal))
}

fn authorize(state: &AppState, principal: &Principal, action: Action) -> Option<Response> {
    if !state.auth.is_enabled() {
        return None;
    }
    state
        .auth
        .require(principal, Permission::new(Resource::Skills, action))
        .err()
        .map(phoenix_error)
}

async fn list_active_skills(State(state): State<AppState>, principal: Principal) -> Response {
    if let Some(response) = authorize(&state, &principal, Action::Read) {
        return response;
    }
    match state.store.list_active_skills(500).await {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposalQuery {
    name: Option<String>,
    state: Option<String>,
    limit: Option<usize>,
}

async fn list_proposals(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ProposalQuery>,
) -> Response {
    if let Some(response) = authorize(&state, &principal, Action::Admin) {
        return response;
    }
    match state
        .store
        .list_skill_proposals(
            query.name.as_deref(),
            query.state.as_deref(),
            query.limit.unwrap_or(100),
        )
        .await
    {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateProposalRequest {
    name: String,
    base_revision: i64,
    description: String,
    instructions: String,
    rationale: String,
    evidence: Option<String>,
}

async fn create_proposal(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<CreateProposalRequest>,
) -> Response {
    if let Some(response) = authorize(&state, &principal, Action::Admin) {
        return response;
    }
    let redact = |value: &str| redact_secrets(&state, value);
    let description = redact(&input.description);
    let instructions = redact(&input.instructions);
    let rationale = redact(&input.rationale);
    let evidence = input.evidence.as_deref().map(redact);
    match state
        .store
        .create_skill_proposal(
            &input.name,
            input.base_revision,
            &description,
            &instructions,
            &rationale,
            evidence.as_deref(),
            &principal.id.to_string(),
        )
        .await
    {
        Ok(proposal) => (StatusCode::CREATED, Json(json!({"data": proposal}))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewRequest {
    approve: bool,
    note: Option<String>,
}

async fn review_proposal(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<String>,
    Json(input): Json<ReviewRequest>,
) -> Response {
    if let Some(response) = authorize(&state, &principal, Action::Admin) {
        return response;
    }
    let reviewer = principal.id.to_string();
    let note = input
        .note
        .as_deref()
        .map(|value| redact_secrets(&state, value));
    match state
        .store
        .review_skill_proposal(&id, input.approve, &reviewer, note.as_deref())
        .await
    {
        Ok(proposal) => Json(json!({"data": proposal})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn list_revisions(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    if let Some(response) = authorize(&state, &principal, Action::Admin) {
        return response;
    }
    match state.store.list_skill_revisions(&name, 100).await {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RollbackRequest {
    revision: i64,
    reason: String,
}

async fn rollback_skill(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(input): Json<RollbackRequest>,
) -> Response {
    if let Some(response) = authorize(&state, &principal, Action::Admin) {
        return response;
    }
    let reason = redact_secrets(&state, &input.reason);
    match state
        .store
        .rollback_skill(&name, input.revision, &principal.id.to_string(), &reason)
        .await
    {
        Ok(revision) => (StatusCode::CREATED, Json(json!({"data": revision}))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

fn redact_secrets(state: &AppState, value: &str) -> String {
    let secrets: Vec<&str> = state
        .config
        .providers
        .iter()
        .flat_map(|provider| {
            std::iter::once(provider.api_key.expose())
                .chain(provider.headers.values().map(String::as_str))
        })
        .chain(
            state
                .config
                .server
                .api_token
                .iter()
                .map(|token| token.expose()),
        )
        .collect();
    phoenix_security::Redactor::new()
        .with_secrets(&secrets)
        .redact(value)
}
