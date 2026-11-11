//! Owner-scoped proactive agenda and candidate decisions.
//!
//! Intake is deliberately a proposal-only surface. It records signals and evidence, ranks
//! candidates deterministically, and lets a user accept, dismiss, snooze, or complete them.
//! It never starts a tool, automation, goal plan, or external side effect.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_core::Budget;
use phoenix_core::GoalId;
use phoenix_storage_surrealdb::GoalRow;
use phoenix_storage_surrealdb::{
    ProactiveCandidate, ProactiveCandidateDecision, ProactiveCandidateInput,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/proactive/signals",
            get(list_signals).post(enqueue_signal),
        )
        .route("/api/proactive/signals/{id}/retry", post(retry_signal))
        .route("/api/proactive/signals/{id}/events", get(signal_events))
        .route(
            "/api/proactive/notifications/preferences",
            get(notification_preferences).put(set_notification_preferences),
        )
        .route(
            "/api/proactive/notifications/receipts",
            get(notification_receipts),
        )
        .route("/api/proactive/candidates", get(list).post(create))
        .route("/api/proactive/candidates/{id}", get(show))
        .route("/api/proactive/candidates/{id}/events", get(events))
        .route(
            "/api/proactive/candidates/{id}/outcomes",
            get(outcomes).post(record_outcome),
        )
        .route("/api/proactive/candidates/{id}/promote", post(promote))
        .route(
            "/api/proactive/candidates/{id}/promote/plan",
            post(promote_plan),
        )
        .route(
            "/api/proactive/candidates/{id}/plan/approve",
            post(approve_plan),
        )
        .route(
            "/api/proactive/candidates/{id}/plan/digest",
            post(plan_digest),
        )
        .route(
            "/api/proactive/candidates/{id}/plan/activate",
            post(activate_approved_plan),
        )
        .route("/api/proactive/goals/{id}/events", get(goal_events))
        .route("/api/proactive/metrics", get(metrics))
        .route("/api/proactive/candidates/{id}/accept", post(accept))
        .route("/api/proactive/candidates/{id}/dismiss", post(dismiss))
        .route("/api/proactive/candidates/{id}/snooze", post(snooze))
        .route("/api/proactive/candidates/{id}/unsnooze", post(unsnooze))
        .route("/api/proactive/candidates/{id}/complete", post(complete))
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    /// One candidate status, or `all` for recent history. Defaults to proposed items.
    pub status: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct SignalListQuery {
    pub status: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct OutcomeRequest {
    kind: String,
    rating: Option<i8>,
    #[serde(default)]
    detail: Value,
}

async fn outcomes(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.outcomes(&owner_id, &id, 100).await {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn record_outcome(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
    Json(request): Json<OutcomeRequest>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    if !matches!(
        request.kind.as_str(),
        "useful" | "not_useful" | "false_positive"
    ) || request
        .rating
        .is_some_and(|rating| !(-2..=2).contains(&rating))
        || serde_json::to_vec(&request.detail).map_or(true, |detail| detail.len() > 4_000)
    {
        return api_error(StatusCode::BAD_REQUEST, "invalid proactive outcome");
    }
    let candidate = match repository.get(&owner_id, &id).await {
        Ok(Some(candidate)) => candidate,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "proactive candidate not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let input = phoenix_storage_surrealdb::ProactiveOutcomeInput {
        kind: request.kind,
        rating: request.rating,
        detail: request.detail,
    };
    match repository
        .record_outcome(&owner_id, &candidate.id, &input)
        .await
    {
        Ok(Some(outcome)) => Json(json!({"outcome": outcome})).into_response(),
        Ok(None) => unavailable(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn list_signals(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Query(query): Query<SignalListQuery>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let status = match query.status.as_deref().unwrap_or("all") {
        "all" => None,
        value @ ("queued" | "leased" | "completed" | "dead") => Some(value),
        _ => return api_error(StatusCode::BAD_REQUEST, "unknown signal status"),
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository
        .list_signals(&owner_id, status, query.limit.unwrap_or(50))
        .await
    {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn retry_signal(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.retry_signal(&owner_id, &id).await {
        Ok(Some(signal)) => Json(json!({"signal": signal})).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "proactive signal not found"),
        Err(error) => {
            let status = if matches!(error, phoenix_core::PhoenixError::Invalid(_)) {
                StatusCode::BAD_REQUEST
            } else if error.to_string().contains("only dead-lettered")
                || error.to_string().contains("retry limit")
            {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            api_error(status, &error.to_string())
        }
    }
}

async fn signal_events(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.get_signal(&owner_id, &id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "proactive signal not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
    match repository.signal_events(&owner_id, &id, 100).await {
        Ok(events) => Json(json!({"data": events})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

#[derive(Debug, Deserialize)]
pub struct CreateBody {
    pub dedup_key: String,
    pub source: String,
    pub source_event_id: Option<String>,
    pub title: String,
    pub summary: String,
    pub evidence: Value,
    pub confidence: f64,
    pub urgency: f64,
    pub impact: f64,
    pub risk: f64,
    pub goal_id: Option<String>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DecisionBody {
    pub reason: Option<String>,
    pub snoozed_until: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct NotificationPreferencesBody {
    pub enabled: bool,
    pub minimum_priority: f64,
    pub quiet_start: Option<String>,
    pub quiet_end: Option<String>,
    pub timezone: String,
}

#[derive(Debug, Deserialize)]
pub struct PlanApprovalBody {
    pub goal_id: String,
    pub plan_digest: String,
}

#[derive(Debug, Deserialize)]
pub struct PlanDigestBody {
    pub goal_id: String,
}

async fn plan_digest(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(candidate_id): Path<String>,
    Json(body): Json<PlanDigestBody>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::FORBIDDEN,
            "plan review requires an owner-bound user session",
        );
    }
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    let tasks = match state.task_repository.as_ref() {
        Some(tasks) => tasks.scoped_to(&owner_id),
        None => return unavailable(),
    };
    let goal_id = match body.goal_id.parse::<GoalId>() {
        Ok(goal_id) => goal_id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let budget = match tasks.get_goal(goal_id).await {
        Ok(Some(goal)) => match goal
            .budget
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Budget>(raw).ok())
        {
            Some(budget) if !budget.is_unlimited() => budget,
            _ => {
                return api_error(
                    StatusCode::CONFLICT,
                    "proactive plan requires a valid finite execution budget",
                )
            }
        },
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    match repository.current_plan_digest(&owner_id, &candidate_id, &body.goal_id).await {
        Ok(plan_digest) => Json(json!({"candidate_id": candidate_id, "goal_id": body.goal_id, "plan_digest": plan_digest, "budget": budget, "approval_required": true})).into_response(),
        Err(error) => {
            let status = if matches!(error, phoenix_core::PhoenixError::Invalid(_)) { StatusCode::CONFLICT } else if matches!(error, phoenix_core::PhoenixError::NotFound { .. }) { StatusCode::NOT_FOUND } else { StatusCode::INTERNAL_SERVER_ERROR };
            api_error(status, &error.to_string())
        }
    }
}

async fn approve_plan(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(candidate_id): Path<String>,
    Json(body): Json<PlanApprovalBody>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::FORBIDDEN,
            "plan approval requires an owner-bound user session",
        );
    }
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository
        .approve_plan(&owner_id, &candidate_id, &body.goal_id, &body.plan_digest)
        .await
    {
        Ok(approval) => Json(json!({"approval": approval, "activated": false})).into_response(),
        Err(error) => {
            let status = if matches!(error, phoenix_core::PhoenixError::Invalid(_)) {
                StatusCode::CONFLICT
            } else if matches!(error, phoenix_core::PhoenixError::NotFound { .. }) {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            api_error(status, &error.to_string())
        }
    }
}

async fn activate_approved_plan(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(candidate_id): Path<String>,
    Json(body): Json<PlanApprovalBody>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::FORBIDDEN,
            "plan activation requires an owner-bound user session",
        );
    }
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository
        .activate_approved_plan(&owner_id, &candidate_id, &body.goal_id, &body.plan_digest)
        .await
    {
        Ok(approval) => {
            Json(json!({"approval": approval, "activated": true, "goal_state": "active"}))
                .into_response()
        }
        Err(error) => {
            let status = if matches!(error, phoenix_core::PhoenixError::Invalid(_)) {
                StatusCode::CONFLICT
            } else if matches!(error, phoenix_core::PhoenixError::NotFound { .. }) {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            api_error(status, &error.to_string())
        }
    }
}

async fn goal_events(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(raw_id): Path<String>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let goal_id = match raw_id.parse::<GoalId>() {
        Ok(goal_id) => goal_id,
        Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
    };
    let Some(tasks) = state.task_repository.as_ref() else {
        return unavailable();
    };
    match tasks.scoped_to(&owner_id).get_goal(goal_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.goal_events(&owner_id, &raw_id, 200).await {
        Ok(events) => Json(json!({"data": events})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn metrics(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.metrics(&owner_id).await {
        Ok(metrics) => Json(json!({"metrics": metrics})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn notification_preferences(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.notification_preferences(&owner_id).await {
        Ok(preferences) => Json(json!({"preferences": preferences})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn set_notification_preferences(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Json(body): Json<NotificationPreferencesBody>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    let preferences = phoenix_storage_surrealdb::ProactiveNotificationPreferences {
        owner_id,
        enabled: body.enabled,
        minimum_priority: body.minimum_priority,
        quiet_start: body.quiet_start,
        quiet_end: body.quiet_end,
        timezone: body.timezone,
        updated_at: String::new(),
    };
    match repository.set_notification_preferences(&preferences).await {
        Ok(preferences) => Json(json!({"preferences": preferences})).into_response(),
        Err(error) => {
            let status = if matches!(error, phoenix_core::PhoenixError::Invalid(_)) {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            api_error(status, &error.to_string())
        }
    }
}

async fn notification_receipts(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.list_notification_receipts(&owner_id, 100).await {
        Ok(receipts) => Json(json!({"data": receipts})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn candidate_json(candidate: &ProactiveCandidate) -> Value {
    json!({
        "id": candidate.id,
        "dedup_key": candidate.dedup_key,
        "source": candidate.source,
        "source_event_id": candidate.source_event_id,
        "title": candidate.title,
        "summary": candidate.summary,
        "evidence": candidate.evidence,
        "confidence": candidate.confidence,
        "urgency": candidate.urgency,
        "impact": candidate.impact,
        "risk": candidate.risk,
        "priority": candidate.priority,
        "rationale": candidate.rationale,
        "status": candidate.status,
        "goal_id": candidate.goal_id,
        "promoted_goal_id": candidate.promoted_goal_id,
        "decision_reason": candidate.decision_reason,
        "snoozed_until": candidate.snoozed_until,
        "expires_at": candidate.expires_at,
        "created_at": candidate.created_at,
        "updated_at": candidate.updated_at,
        "last_seen_at": candidate.last_seen_at,
        "score_version": candidate.score_version,
    })
}

async fn owner(
    state: &AppState,
    principal: &phoenix_security::identity::Principal,
) -> Result<String, Response> {
    crate::resolve_owner(state, principal).await.ok_or_else(|| {
        api_error(
            StatusCode::FORBIDDEN,
            "a user owner is required for the proactive inbox",
        )
    })
}

async fn list(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Query(query): Query<ListQuery>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let status = match query.status.as_deref().unwrap_or("proposed") {
        "all" => None,
        value @ ("proposed" | "accepted" | "dismissed" | "snoozed" | "completed" | "expired") => {
            Some(value)
        }
        _ => return api_error(StatusCode::BAD_REQUEST, "unknown candidate status"),
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository
        .list(&owner_id, status, query.limit.unwrap_or(50))
        .await
    {
        Ok(rows) => Json(json!({"data": rows.iter().map(candidate_json).collect::<Vec<_>>() }))
            .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn create(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Json(body): Json<CreateBody>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let input = ProactiveCandidateInput {
        owner_id,
        dedup_key: body.dedup_key,
        source: body.source,
        source_event_id: body.source_event_id,
        title: body.title,
        summary: body.summary,
        evidence: body.evidence,
        confidence: body.confidence,
        urgency: body.urgency,
        impact: body.impact,
        risk: body.risk,
        goal_id: body.goal_id,
        expires_at: body.expires_at,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.upsert(&input).await {
        Ok(result) if result.suppressed => (
            StatusCode::ACCEPTED,
            Json(json!({"suppressed": true, "reason": "dismissal cooldown is active"})),
        )
            .into_response(),
        Ok(result) => {
            let status = if result.deduplicated {
                StatusCode::OK
            } else {
                StatusCode::CREATED
            };
            let candidate = result.candidate.as_ref().map(candidate_json);
            (status, Json(json!({"candidate": candidate, "deduplicated": result.deduplicated, "suppressed": false}))).into_response()
        }
        Err(error) => {
            let status = if matches!(error, phoenix_core::PhoenixError::Invalid(_)) {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            api_error(status, &error.to_string())
        }
    }
}

async fn enqueue_signal(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Json(body): Json<CreateBody>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let input = ProactiveCandidateInput {
        owner_id,
        dedup_key: body.dedup_key,
        source: body.source,
        source_event_id: body.source_event_id,
        title: body.title,
        summary: body.summary,
        evidence: body.evidence,
        confidence: body.confidence,
        urgency: body.urgency,
        impact: body.impact,
        risk: body.risk,
        goal_id: body.goal_id,
        expires_at: body.expires_at,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.enqueue_signal(&input).await {
        Ok(signal) => {
            let status = if signal.deduplicated {
                StatusCode::OK
            } else {
                StatusCode::ACCEPTED
            };
            (
                status,
                Json(json!({"signal": signal, "idempotent": signal.deduplicated})),
            )
                .into_response()
        }
        Err(error) => {
            let status = if matches!(error, phoenix_core::PhoenixError::Invalid(_)) {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            api_error(status, &error.to_string())
        }
    }
}

async fn show(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.get(&owner_id, &id).await {
        Ok(Some(candidate)) => Json(candidate_json(&candidate)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "proactive candidate not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn events(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository.get(&owner_id, &id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "proactive candidate not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
    match repository.events(&owner_id, &id, 100).await {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn ensure_draft_goal(
    state: &AppState,
    owner_id: &str,
    id: &str,
) -> Result<(GoalRow, bool), Response> {
    let Some(candidates) = state.proactive_candidate_repository.as_ref() else {
        return Err(unavailable());
    };
    let Some(tasks) = state.task_repository.as_ref() else {
        return Err(unavailable());
    };
    let reserved = match candidates.reserve_goal(owner_id, id).await {
        Ok(Some(reserved)) => reserved,
        Ok(None) => {
            return Err(api_error(
                StatusCode::NOT_FOUND,
                "proactive candidate not found",
            ));
        }
        Err(error) => return Err(api_error(StatusCode::CONFLICT, &error.to_string())),
    };
    let (candidate, goal_id, created) = reserved;
    let goal_key = match goal_id.parse::<GoalId>() {
        Ok(goal_id) => goal_id,
        Err(error) => {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("proactive goal reservation returned an invalid goal id: {error}"),
            ));
        }
    };
    // A reservation is persisted before goal creation so a process crash can be
    // retried. On replay, return the existing owner-scoped goal without replacing
    // edits, generated plans, or later lifecycle changes made since promotion.
    match tasks.scoped_to(owner_id).get_goal(goal_key).await {
        Ok(Some(existing)) => return Ok((existing, false)),
        Ok(None) => {}
        Err(error) => {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.to_string(),
            ));
        }
    }
    let created_at = chrono::Utc::now().to_rfc3339();
    let description = format!(
        "{}\n\nPromoted from proactive candidate {} (source: {}, event: {}). Evidence: {}\n\nRanking rationale: {}",
        candidate.summary,
        candidate.id,
        candidate.source,
        candidate
            .source_event_id
            .as_deref()
            .unwrap_or("not provided"),
        candidate.evidence,
        candidate.rationale
    );
    // Promotion establishes a finite execution envelope before a plan can be approved.
    // The saved budget is included in the plan digest and is enforced by the task runtime.
    let budget = Budget {
        max_total_tokens: Some(120_000),
        max_cost_micros: Some(500_000),
        max_steps: Some(24),
        max_tool_calls: Some(40),
        max_wall_clock_secs: Some(600),
        ..Budget::default()
    };
    let budget_json = match serde_json::to_string(&budget) {
        Ok(value) => value,
        Err(error) => {
            return Err(api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("could not serialize proactive execution budget: {error}"),
            ))
        }
    };
    let goal = GoalRow {
        id: goal_id.clone(),
        title: candidate.title,
        description: Some(description),
        state: "draft".to_owned(),
        plan: None,
        created_at,
        updated_at: None,
        completed_at: None,
        budget: Some(budget_json),
        result: None,
    };
    if let Err(error) = tasks.scoped_to(owner_id).insert_goal(&goal).await {
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.to_string(),
        ));
    }
    Ok((goal, created))
}

async fn promote(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let (goal, created) = match ensure_draft_goal(&state, &owner_id, &id).await {
        Ok(goal) => goal,
        Err(response) => return response,
    };
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    (
        status,
        Json(json!({
            "goal": {
                "id": goal.id,
                "title": goal.title,
                "description": goal.description,
                "state": goal.state,
                "plan": goal.plan,
                "created_at": goal.created_at
            },
            "candidate_id": id,
            "state": "draft",
            "idempotent_replay": !created
        })),
    )
        .into_response()
}

async fn promote_plan(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
) -> Response {
    if !principal.can_own_resources() {
        return api_error(
            StatusCode::FORBIDDEN,
            "goal-plan generation requires an owner-bound user session",
        );
    }
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let (goal, _) = match ensure_draft_goal(&state, &owner_id, &id).await {
        Ok(goal) => goal,
        Err(response) => return response,
    };
    crate::generate_goal_plan(State(state), principal, Path(goal.id)).await
}

async fn decide(
    state: AppState,
    principal: phoenix_security::identity::Principal,
    id: String,
    decision: ProactiveCandidateDecision,
    body: DecisionBody,
) -> Response {
    let owner_id = match owner(&state, &principal).await {
        Ok(owner) => owner,
        Err(response) => return response,
    };
    let Some(repository) = state.proactive_candidate_repository.as_ref() else {
        return unavailable();
    };
    match repository
        .decide(
            &owner_id,
            &id,
            decision,
            body.reason.as_deref(),
            body.snoozed_until.as_deref(),
        )
        .await
    {
        Ok(Some(candidate)) => Json(candidate_json(&candidate)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "proactive candidate not found"),
        Err(error) => api_error(StatusCode::BAD_REQUEST, &error.to_string()),
    }
}

async fn accept(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
    Json(body): Json<DecisionBody>,
) -> Response {
    decide(
        state,
        principal,
        id,
        ProactiveCandidateDecision::Accept,
        body,
    )
    .await
}

async fn dismiss(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
    Json(body): Json<DecisionBody>,
) -> Response {
    decide(
        state,
        principal,
        id,
        ProactiveCandidateDecision::Dismiss,
        body,
    )
    .await
}

async fn snooze(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
    Json(body): Json<DecisionBody>,
) -> Response {
    decide(
        state,
        principal,
        id,
        ProactiveCandidateDecision::Snooze,
        body,
    )
    .await
}

async fn unsnooze(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
    Json(body): Json<DecisionBody>,
) -> Response {
    decide(
        state,
        principal,
        id,
        ProactiveCandidateDecision::Unsnooze,
        body,
    )
    .await
}

async fn complete(
    State(state): State<AppState>,
    principal: phoenix_security::identity::Principal,
    Path(id): Path<String>,
    Json(body): Json<DecisionBody>,
) -> Response {
    decide(
        state,
        principal,
        id,
        ProactiveCandidateDecision::Complete,
        body,
    )
    .await
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

fn unavailable() -> Response {
    api_error(
        StatusCode::SERVICE_UNAVAILABLE,
        "the proactive agenda requires its primary SurrealDB repository",
    )
}
