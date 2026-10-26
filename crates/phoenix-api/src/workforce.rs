//! Workforce HTTP surface: bot profiles, the kill switch, swarms, membership and the
//! agent-to-agent message plane.
//!
//! Every mutation is journaled through the storage layer, which is also where all validation
//! lives. Handlers only translate HTTP shapes; state machines stay in `phoenix-core` and
//! `phoenix-storage` so the same rules apply to the API, the worker and the tests.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use phoenix_core::{BotState, Budget, GoalId, SwarmState};
use phoenix_storage::{
    AgentMessageRow, BotPatch, BotRow, SwarmBudget, SwarmStrategy, WorkforceEventRow,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{AppState, ScopedAppState, api_error, phoenix_error};

const ACTOR: &str = "operator";

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/bots", get(list_bots).post(create_bot))
        .route("/api/workers", get(list_workers))
        .route("/api/bots/doctor", get(bot_doctor))
        .route(
            "/api/bots/kill-switch",
            get(get_kill_switch).post(set_kill_switch),
        )
        .route("/api/bots/{bot_id}", get(get_bot).patch(patch_bot))
        .route("/api/bots/{bot_id}/state", post(transition_bot))
        .route("/api/bots/{bot_id}/pause", post(pause_bot))
        .route("/api/bots/{bot_id}/resume", post(resume_bot))
        .route("/api/bots/{bot_id}/heartbeat", post(bot_heartbeat))
        .route("/api/bots/{bot_id}/events", get(bot_events))
        .route("/api/bots/{bot_id}/template", get(export_bot_template))
        .route("/api/bots/template/import", post(import_bot_template))
        .route(
            "/api/bots/{bot_id}/profile/revisions",
            get(bot_profile_revisions),
        )
        .route(
            "/api/bots/{bot_id}/profile/proposals",
            get(bot_profile_proposals).post(create_bot_profile_proposal),
        )
        .route(
            "/api/bots/{bot_id}/profile/proposals/{proposal_id}/review",
            post(review_bot_profile_proposal),
        )
        .route(
            "/api/bots/{bot_id}/profile/rollback",
            post(rollback_bot_profile),
        )
        .route("/api/bots/{bot_id}/dm", post(send_dm))
        .route("/api/bots/{bot_id}/inbox", get(bot_inbox))
        .route(
            "/api/bots/{bot_id}/inbox/{message_id}/read",
            post(read_message),
        )
        .route(
            "/api/bots/{bot_id}/inbox/{message_id}/ack",
            post(ack_message),
        )
        .route("/api/swarms", get(list_swarms).post(create_swarm))
        .route("/api/swarms/{swarm_id}", get(get_swarm))
        .route("/api/swarms/{swarm_id}/start", post(start_swarm))
        .route("/api/swarms/{swarm_id}/pause", post(pause_swarm))
        .route("/api/swarms/{swarm_id}/resume", post(resume_swarm))
        .route("/api/swarms/{swarm_id}/cancel", post(cancel_swarm))
        .route("/api/swarms/{swarm_id}/members", post(add_swarm_member))
        .route(
            "/api/swarms/{swarm_id}/members/{bot_id}",
            delete(remove_swarm_member),
        )
        .route("/api/swarms/{swarm_id}/events", get(swarm_events))
        .route(
            "/api/swarms/{swarm_id}/messages",
            get(swarm_messages).post(post_swarm_message),
        )
        .route("/api/swarms/{swarm_id}/tasks", get(swarm_tasks))
        .route("/api/swarms/{swarm_id}/graph", get(swarm_graph))
}

// ------------------------------------------------------------------ json shapes

fn bot_json(row: &BotRow) -> Value {
    let capabilities: Value = serde_json::from_str(&row.capabilities).unwrap_or_else(|_| json!([]));
    let toolsets: Value = serde_json::from_str(&row.toolsets).unwrap_or_else(|_| json!([]));
    let skills: Value = serde_json::from_str(&row.skills).unwrap_or_else(|_| json!([]));
    let metadata: Value = row
        .metadata
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or(Value::Null);
    let budget: Value = row
        .budget
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or(Value::Null);
    let dispatchable = BotState::parse(&row.state).is_some_and(|state| state.is_dispatchable())
        && row.paused_reason.is_none();
    json!({
        "id": row.id,
        "name": row.name,
        "display_name": row.display_name,
        "role": row.role,
        "state": row.state,
        "model": row.model,
        "soul": row.soul,
        "department": row.department,
        "capabilities": capabilities,
        "toolsets": toolsets,
        "skills": skills,
        "budget": budget,
        "max_concurrency": row.max_concurrency,
        "paused": row.paused_reason.is_some(),
        "paused_reason": row.paused_reason,
        "paused_at": row.paused_at,
        "dispatchable": dispatchable,
        "last_heartbeat_at": row.last_heartbeat_at,
        "heartbeat_task_id": row.heartbeat_task_id,
        "heartbeat_details": row.heartbeat_details,
        "version": row.version,
        "metadata": metadata,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
        "archived_at": row.archived_at,
    })
}

fn swarm_json(row: &phoenix_storage::SwarmRow) -> Value {
    let budget: Value = row
        .budget
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or(Value::Null);
    json!({
        "id": row.id,
        "goal_id": row.goal_id,
        "name": row.name,
        "state": row.state,
        "strategy": row.strategy,
        "max_concurrency": row.max_concurrency,
        "member_limit": phoenix_storage::MAX_SWARM_MEMBERS,
        "budget": budget,
        "plan_summary": row.plan_summary,
        "result": row.result,
        "error": row.error,
        "terminal_reason": row.terminal_reason,
        "created_at": row.created_at,
        "updated_at": row.updated_at,
        "started_at": row.started_at,
        "ended_at": row.ended_at,
    })
}

fn message_json(row: &AgentMessageRow) -> Value {
    let payload: Value = serde_json::from_str(&row.payload).unwrap_or(Value::Null);
    json!({
        "id": row.id,
        "swarm_id": row.swarm_id,
        "topic": row.topic,
        "from_bot": row.from_bot,
        "to_bot": row.to_bot,
        "kind": row.kind,
        "content": row.content,
        "payload": payload,
        "correlation_id": row.correlation_id,
        "status": row.status,
        "read_at": row.read_at,
        "acked_at": row.acked_at,
        "created_at": row.created_at,
    })
}

fn event_json(row: &WorkforceEventRow) -> Value {
    let payload: Value = serde_json::from_str(&row.payload).unwrap_or(Value::Null);
    json!({
        "id": row.id,
        "entity_kind": row.entity_kind,
        "entity_id": row.entity_id,
        "seq": row.seq,
        "kind": row.kind,
        "from_state": row.from_state,
        "to_state": row.to_state,
        "actor": row.actor,
        "message": row.message,
        "payload": payload,
        "created_at": row.created_at,
    })
}

async fn resolve_bot_id(state: &AppState, reference: &str) -> Result<String, Response> {
    match state.bots().get_bot(reference).await {
        Ok(Some(bot)) => return Ok(bot.id),
        Ok(None) => {}
        Err(error) => return Err(phoenix_error(error)),
    }
    match state.bots().get_bot_by_name(reference).await {
        Ok(Some(bot)) => Ok(bot.id),
        Ok(None) => Err(api_error(
            StatusCode::NOT_FOUND,
            format!("unknown bot `{reference}`"),
        )),
        Err(error) => Err(phoenix_error(error)),
    }
}

async fn bot_or_404(state: &AppState, bot_id: &str) -> Result<BotRow, Response> {
    match state.bots().get_bot(bot_id).await {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "bot not found")),
        Err(error) => Err(phoenix_error(error)),
    }
}

async fn swarm_or_404(
    state: &AppState,
    swarm_id: &str,
) -> Result<phoenix_storage::SwarmRow, Response> {
    match state.swarms().get_swarm(swarm_id).await {
        Ok(Some(swarm)) => Ok(swarm),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "swarm not found")),
        Err(error) => Err(phoenix_error(error)),
    }
}

// ------------------------------------------------------------------ bot handlers

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBotRequest {
    name: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    soul: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    department: Option<String>,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    toolsets: Vec<String>,
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    budget: Option<Budget>,
    #[serde(default)]
    max_concurrency: Option<u32>,
    #[serde(default)]
    metadata: Option<Value>,
}

async fn create_bot(
    State(state): State<AppState>,
    Json(input): Json<CreateBotRequest>,
) -> Response {
    let role = input.role.as_deref().unwrap_or("general");
    match state
        .swarms()
        .create_bot(
            &input.name,
            input.display_name.as_deref(),
            role,
            input.soul.as_deref(),
            input.model.as_deref(),
            input.department.as_deref(),
            &input.capabilities,
            &input.toolsets,
            &input.skills,
            input.budget,
            input.max_concurrency.unwrap_or(1),
            input.metadata.as_ref(),
            ACTOR,
        )
        .await
    {
        Ok(bot) => (StatusCode::CREATED, Json(json!({"data": bot_json(&bot)}))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
struct ListBotsQuery {
    status: Option<String>,
    department: Option<String>,
    limit: Option<usize>,
}

async fn list_bots(State(state): State<AppState>, Query(query): Query<ListBotsQuery>) -> Response {
    let rows = match state
        .store
        .list_bots(
            query.status.as_deref(),
            query.department.as_deref(),
            query.limit.unwrap_or(200),
        )
        .await
    {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    let kill_switch = match state.bots().get_kill_switch().await {
        Ok(switch) => switch,
        Err(error) => return phoenix_error(error),
    };
    Json(json!({
        "data": rows.iter().map(bot_json).collect::<Vec<_>>(),
        "kill_switch": {
            "active": kill_switch.active,
            "reason": kill_switch.reason,
            "changed_at": kill_switch.changed_at,
        }
    }))
    .into_response()
}

#[derive(Deserialize)]
struct WorkerListQuery {
    limit: Option<usize>,
}

/// This endpoint reports recent bot heartbeats. A fresh heartbeat is a liveness
/// signal, not proof of an open worker socket or dispatch capacity.
async fn list_workers(state: ScopedAppState, Query(query): Query<WorkerListQuery>) -> Response {
    let limit = query.limit.unwrap_or(250).clamp(1, 500);
    let bots = match state.bots().list_bots(None, None, limit).await {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    let now = chrono::Utc::now();
    let rows = bots.iter().map(|bot| {
        let heartbeat = bot.last_heartbeat_at.as_deref().and_then(|raw| {
            chrono::DateTime::parse_from_rfc3339(raw).ok().map(|time| {
                now.signed_duration_since(time.with_timezone(&chrono::Utc)).num_milliseconds()
            })
        });
        let liveness = match heartbeat {
            Some(age) if age >= 0 && age <= 90_000 => "online",
            Some(_) => "stale",
            None => "unknown",
        };
        json!({
            "id": bot.id,
            "name": bot.name,
            "role": bot.role,
            "state": bot.state,
            "liveness": liveness,
            "last_heartbeat_at": bot.last_heartbeat_at,
            "seconds_since_heartbeat": heartbeat.map(|age| age.max(0) as f64 / 1000.0),
            "dispatchable": BotState::parse(&bot.state).is_some_and(|state| state.is_dispatchable()) && bot.paused_reason.is_none(),
            "paused_reason": bot.paused_reason,
        })
    }).collect::<Vec<_>>();
    let count = |status: &str| rows.iter().filter(|row| row["liveness"] == status).count();
    Json(json!({
        "data": rows,
        "summary": {
            "reported": bots.len(),
            "online_heartbeat": count("online"),
            "stale_heartbeat": count("stale"),
            "liveness_unknown": count("unknown"),
            "limit": limit,
            "truncated": bots.len() == limit,
        },
        "basis": "bot heartbeat age; open worker sessions are not reported",
        "stale_after_seconds": 90,
    })).into_response()
}

async fn get_bot(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let bot = match bot_or_404(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let usage = match state.bots().bot_usage_totals(&bot.id).await {
        Ok(usage) => usage,
        Err(error) => return phoenix_error(error),
    };
    let unread = match state.bots().bot_inbox_unread_count(&bot.id).await {
        Ok(count) => count,
        Err(error) => return phoenix_error(error),
    };
    Json(json!({
        "data": bot_json(&bot),
        "usage": {
            "runs": usage.runs,
            "input_tokens": usage.input_tokens,
            "output_tokens": usage.output_tokens,
            "cost_micros": usage.cost_micros,
        },
        "unread_messages": unread,
    }))
    .into_response()
}

async fn patch_bot(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(patch): Json<BotPatch>,
) -> Response {
    match state.bots().patch_bot(&bot_id, patch, ACTOR).await {
        Ok(bot) => Json(json!({"data": bot_json(&bot)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateProfileProposalRequest {
    base_version: i64,
    proposed_soul: Option<String>,
    rationale: String,
    evidence: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewProfileProposalRequest {
    approve: bool,
    note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RollbackProfileRequest {
    revision: i64,
    reason: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ProfileProposalQuery {
    state: Option<String>,
    limit: Option<usize>,
}

fn redact_profile_text(config: &phoenix_config::Config, value: &str) -> String {
    let mut secrets: Vec<&str> = config
        .providers
        .iter()
        .flat_map(|provider| {
            std::iter::once(provider.api_key.expose())
                .chain(provider.headers.values().map(String::as_str))
        })
        .collect();
    if let Some(token) = config.server.api_token.as_ref() {
        secrets.push(token.expose());
    }
    phoenix_security::Redactor::new()
        .with_secrets(&secrets)
        .redact(value)
}

async fn bot_profile_revisions(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
) -> Response {
    if let Err(response) = bot_or_404(&state, &bot_id).await {
        return response;
    }
    match state.bots().list_bot_profile_revisions(&bot_id, 100).await {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn bot_profile_proposals(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Query(query): Query<ProfileProposalQuery>,
) -> Response {
    if let Err(response) = bot_or_404(&state, &bot_id).await {
        return response;
    }
    match state
        .store
        .list_bot_profile_proposals(&bot_id, query.state.as_deref(), query.limit.unwrap_or(100))
        .await
    {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn create_bot_profile_proposal(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(input): Json<CreateProfileProposalRequest>,
) -> Response {
    let bot = match bot_or_404(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let soul = input
        .proposed_soul
        .as_deref()
        .map(|s| redact_profile_text(&state.config, s));
    let rationale = redact_profile_text(&state.config, &input.rationale);
    let evidence = input
        .evidence
        .as_deref()
        .map(|s| redact_profile_text(&state.config, s));
    match state
        .store
        .create_bot_profile_proposal(
            &bot.id,
            input.base_version,
            soul.as_deref(),
            &rationale,
            evidence.as_deref(),
            ACTOR,
        )
        .await
    {
        Ok(proposal) => (StatusCode::CREATED, Json(json!({"data": proposal}))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn review_bot_profile_proposal(
    State(state): State<AppState>,
    Path((bot_id, proposal_id)): Path<(String, String)>,
    Json(input): Json<ReviewProfileProposalRequest>,
) -> Response {
    let note = input
        .note
        .as_deref()
        .map(|s| redact_profile_text(&state.config, s));
    match state
        .store
        .review_bot_profile_proposal(&bot_id, &proposal_id, input.approve, ACTOR, note.as_deref())
        .await
    {
        Ok(proposal) => Json(json!({"data": proposal})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn rollback_bot_profile(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(input): Json<RollbackProfileRequest>,
) -> Response {
    let reason = redact_profile_text(&state.config, &input.reason);
    match state
        .store
        .rollback_bot_profile(&bot_id, input.revision, ACTOR, &reason)
        .await
    {
        Ok((bot, revision)) => {
            Json(json!({"data": bot_json(&bot), "revision": revision})).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransitionBotRequest {
    state: String,
    #[serde(default)]
    reason: Option<String>,
}

async fn transition_bot(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(input): Json<TransitionBotRequest>,
) -> Response {
    let Some(next) = BotState::parse(&input.state) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            format!(
                "unknown bot state `{}`; expected active, sleeping, suspended or archived",
                input.state
            ),
        );
    };
    match state
        .store
        .transition_bot_state(&bot_id, next, ACTOR, input.reason.as_deref())
        .await
    {
        Ok(bot) => Json(json!({"data": bot_json(&bot)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReasonRequest {
    reason: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct OptionalReason {
    #[serde(default)]
    reason: Option<String>,
}

impl OptionalReason {
    fn trimmed(self) -> Option<String> {
        self.reason
            .map(|reason| reason.trim().to_string())
            .filter(|reason| !reason.is_empty())
    }
}

async fn pause_bot(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(input): Json<ReasonRequest>,
) -> Response {
    if input.reason.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "pausing a bot requires a reason");
    }
    match state.bots().pause_bot(&bot_id, &input.reason, ACTOR).await {
        Ok(bot) => Json(json!({"data": bot_json(&bot)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn resume_bot(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    match state.bots().resume_bot(&bot_id, ACTOR).await {
        Ok(bot) => Json(json!({"data": bot_json(&bot)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HeartbeatRequest {
    #[serde(default)]
    task_id: Option<String>,
    #[serde(default)]
    details: Option<String>,
}

async fn bot_heartbeat(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(input): Json<HeartbeatRequest>,
) -> Response {
    match state
        .store
        .heartbeat_bot(&bot_id, input.task_id.as_deref(), input.details.as_deref())
        .await
    {
        Ok(bot) => Json(json!({"data": bot_json(&bot)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
struct LimitQuery {
    limit: Option<usize>,
}

async fn bot_events(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Query(query): Query<LimitQuery>,
) -> Response {
    if let Err(response) = bot_or_404(&state, &bot_id).await {
        return response;
    }
    match state
        .store
        .bot_events(&bot_id, query.limit.unwrap_or(100))
        .await
    {
        Ok(rows) => {
            Json(json!({"data": rows.iter().map(event_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

async fn get_kill_switch(State(state): State<AppState>) -> Response {
    match state.bots().get_kill_switch().await {
        Ok(switch) => Json(json!({
            "data": {
                "active": switch.active,
                "reason": switch.reason,
                "changed_at": switch.changed_at,
            }
        }))
        .into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KillSwitchRequest {
    active: bool,
    #[serde(default)]
    reason: Option<String>,
}

async fn set_kill_switch(
    State(state): State<AppState>,
    Json(input): Json<KillSwitchRequest>,
) -> Response {
    match state
        .store
        .set_kill_switch(input.active, input.reason.as_deref(), ACTOR)
        .await
    {
        Ok(switch) => Json(json!({
            "data": {
                "active": switch.active,
                "reason": switch.reason,
                "changed_at": switch.changed_at,
            }
        }))
        .into_response(),
        Err(error) => phoenix_error(error),
    }
}

// ------------------------------------------------------------------ messaging handlers

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DmRequest {
    to: String,
    message: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    swarm_id: Option<String>,
    #[serde(default)]
    correlation_id: Option<String>,
    #[serde(default)]
    payload: Option<Value>,
}

async fn send_dm(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(input): Json<DmRequest>,
) -> Response {
    let sender = match bot_or_404(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let recipient = match resolve_bot_id(&state, &input.to).await {
        Ok(reference) => reference,
        Err(response) => return response,
    };
    match state
        .agent_messages()
        .send_agent_message(
            input.swarm_id.as_deref(),
            None,
            &sender.id,
            Some(&recipient),
            input.kind.as_deref(),
            &input.message,
            input.payload.as_ref(),
            input.correlation_id.as_deref(),
        )
        .await
    {
        Ok(row) => (
            StatusCode::CREATED,
            Json(json!({"data": message_json(&row)})),
        )
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
struct InboxQuery {
    unread_only: Option<bool>,
    limit: Option<usize>,
}

async fn bot_inbox(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Query(query): Query<InboxQuery>,
) -> Response {
    if let Err(response) = bot_or_404(&state, &bot_id).await {
        return response;
    }
    let rows = match state
        .agent_messages()
        .bot_inbox(
            &bot_id,
            query.unread_only.unwrap_or(true),
            query.limit.unwrap_or(100),
        )
        .await
    {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    let unread = match state.bots().bot_inbox_unread_count(&bot_id).await {
        Ok(count) => count,
        Err(error) => return phoenix_error(error),
    };
    Json(json!({
        "data": rows.iter().map(message_json).collect::<Vec<_>>(),
        "unread_count": unread,
    }))
    .into_response()
}

async fn read_message(
    State(state): State<AppState>,
    Path((bot_id, message_id)): Path<(String, String)>,
) -> Response {
    match state
        .agent_messages()
        .mark_agent_message_read(&message_id, &bot_id)
        .await
    {
        Ok(row) => Json(json!({"data": message_json(&row)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn ack_message(
    State(state): State<AppState>,
    Path((bot_id, message_id)): Path<(String, String)>,
) -> Response {
    match state
        .agent_messages()
        .ack_agent_message(&message_id, &bot_id)
        .await
    {
        Ok(row) => Json(json!({"data": message_json(&row)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

// ------------------------------------------------------------------ swarm handlers

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwarmMemberInput {
    bot_id: String,
    #[serde(default)]
    role: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateSwarmRequest {
    goal_id: String,
    #[serde(default)]
    strategy: SwarmStrategy,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    max_concurrency: Option<u32>,
    #[serde(default)]
    budget: Option<SwarmBudget>,
    #[serde(default)]
    plan_summary: Option<String>,
    members: Vec<SwarmMemberInput>,
}

async fn create_swarm(state: ScopedAppState, Json(input): Json<CreateSwarmRequest>) -> Response {
    let Ok(goal_id) = input.goal_id.parse::<GoalId>() else {
        return api_error(StatusCode::BAD_REQUEST, "invalid goal id");
    };
    let members: Vec<(String, Option<String>)> = input
        .members
        .into_iter()
        .map(|member| (member.bot_id, member.role))
        .collect();
    // The specification lint runs before the swarm is registered. In the default `warn`
    // mode the findings are reported and the swarm is registered; in `refuse` mode a plan
    // that could not succeed is refused rather than discovered to be unusable later.
    if state.config.security.plan_lint.trim() == "refuse" {
        if let Some(reason) = lint_refuses(&state, goal_id).await {
            return api_error(StatusCode::CONFLICT, &reason);
        }
    }
    match state
        .swarms()
        .create_swarm(
            goal_id,
            input.strategy,
            input.name.as_deref(),
            input.max_concurrency.unwrap_or(1),
            input.budget,
            input.plan_summary.as_deref(),
            &members,
            ACTOR,
        )
        .await
    {
        Ok(swarm) => {
            // The lint's findings travel with the answer even when they do not refuse the
            // registration: an operator should see what is questionable about the plan.
            let findings = lint_findings(&state, goal_id).await;
            (
                StatusCode::CREATED,
                Json(json!({
                    "data": swarm_json(&swarm),
                    "lint": findings,
                })),
            )
                .into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

/// The plan of a goal, in the shape the projection and the lint read it.
async fn plan_of(
    state: &AppState,
    goal_id: GoalId,
) -> Vec<phoenix_orchestrator::projection::PlanTask> {
    let task_repository = state.tasks();
    let Ok(tasks) = task_repository.list_tasks_by_goal(goal_id).await else {
        return Vec::new();
    };
    let mut plan = Vec::with_capacity(tasks.len());
    for task in &tasks {
        let Ok(task_id) = task.id.parse::<phoenix_core::TaskId>() else {
            continue;
        };
        let dependencies = task_repository
            .list_task_dependencies(task_id)
            .await
            .unwrap_or_default();
        plan.push(phoenix_orchestrator::projection::PlanTask {
            id: task.id.clone(),
            title: task.title.clone(),
            depends_on: dependencies.into_iter().map(|id| id.to_string()).collect(),
            role: task.role.clone(),
            acceptance: task.acceptance.clone(),
        });
    }
    plan
}

/// The reason the lint refuses the goal's plan, when it does.
///
/// A goal with no plan is not refused: the swarm may be the thing that plans the work.
async fn lint_refuses(state: &AppState, goal_id: GoalId) -> Option<String> {
    let plan = plan_of(state, goal_id).await;
    if plan.is_empty() {
        return None;
    }
    let workspace = state.config.security.workspace_roots.first().cloned();
    let findings = phoenix_orchestrator::projection::lint_plan(&plan, workspace.as_deref());
    let refusals = findings
        .iter()
        .filter(|finding| {
            finding.severity == phoenix_orchestrator::projection::LintSeverity::Refuse
        })
        .map(|finding| format!("{}: {}", finding.task, finding.message))
        .collect::<Vec<_>>();
    if refusals.is_empty() {
        None
    } else {
        Some(format!(
            "the specification lint refused the plan: {}",
            refusals.join("; ")
        ))
    }
}

/// The findings of the specification lint for a goal's plan, whether or not they refuse.
async fn lint_findings(
    state: &AppState,
    goal_id: GoalId,
) -> Vec<phoenix_orchestrator::projection::LintFinding> {
    let plan = plan_of(state, goal_id).await;
    let workspace = state.config.security.workspace_roots.first().cloned();
    phoenix_orchestrator::projection::lint_plan(&plan, workspace.as_deref())
}

/// The template of a bot, ready to be written to a `.alphabot.json` file.
///
/// The export is scanned before it leaves: a template that holds a secret is refused, and
/// the refusal names the field rather than repeating the value.
async fn export_bot_template(
    State(state): State<AppState>,
    axum::extract::Path(bot_id): axum::extract::Path<String>,
) -> Response {
    let bot = match state.bots().get_bot(&bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "bot not found"),
        Err(error) => return phoenix_error(error),
    };
    let template = serde_json::json!({
        "name": bot.name,
        "display_name": bot.display_name,
        "role": bot.role,
        "department": bot.department,
        "soul": bot.soul,
        "capabilities": bot.capabilities,
        "toolsets": bot.toolsets,
        "skills": bot.skills,
        "budget": bot.budget,
        "metadata": bot.metadata,
    });
    let report = phoenix_security::ScanReport::new(phoenix_security::scan_json(&template));
    if !report.clean {
        return Json(json!({
            "exported": false,
            "scan": report.to_json(),
        }))
        .into_response();
    }
    Json(json!({"exported": true, "template": template})).into_response()
}

/// Import a bot template.
///
/// The import is scanned before the bot is created: a template that holds a secret is
/// refused, and the refusal names the field rather than repeating the value.
async fn import_bot_template(
    State(state): State<AppState>,
    Json(template): Json<serde_json::Value>,
) -> Response {
    let report = phoenix_security::ScanReport::new(phoenix_security::scan_json(&template));
    if !report.clean {
        return Json(json!({
            "imported": false,
            "scan": report.to_json(),
        }))
        .into_response();
    }
    let Some(name) = template.get("name").and_then(Value::as_str) else {
        return api_error(StatusCode::BAD_REQUEST, "the template needs a name");
    };
    let list = |key: &str| -> Vec<String> {
        template
            .get(key)
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let text = |key: &str| -> Option<String> {
        template
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let role = text("role").unwrap_or_else(|| "general".to_string());
    match state
        .store
        .create_bot(
            name,
            text("display_name").as_deref(),
            &role,
            text("soul").as_deref(),
            text("model").as_deref(),
            text("department").as_deref(),
            &list("capabilities"),
            &list("toolsets"),
            &list("skills"),
            None,
            1,
            template.get("metadata"),
            ACTOR,
        )
        .await
    {
        Ok(bot) => (
            StatusCode::CREATED,
            Json(json!({"imported": true, "data": bot_json(&bot)})),
        )
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

/// The Bot Forge Doctor.
///
/// The doctor reads the roster and reports what looks wrong with it. It is a check, not a
/// repair: a bot that is paused, a routine that runs too often, a bot that can reach a
/// shell on the real host, a bot with no journal, and a sandbox the host cannot use.
///
/// Every finding names the bot it is about and the rule that produced it, so an operator can
/// judge it rather than act on it blindly.
async fn bot_doctor(State(state): State<AppState>) -> Response {
    let bots = match state.bots().list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return phoenix_error(error),
    };
    let sandbox_mode = match state.config.security.process_sandbox {
        phoenix_core::ProcessSandboxMode::Disabled => "disabled",
        phoenix_core::ProcessSandboxMode::TrustedLocal => "trusted_local",
        phoenix_core::ProcessSandboxMode::OsEnforced => "os_enforced",
    };
    let sandbox_available = phoenix_sandbox::backend_available();
    let mut findings: Vec<Value> = Vec::new();

    for bot in &bots {
        // An open blocker: the bot is paused and says why.
        if bot.state == "paused" {
            findings.push(json!({
                "bot": bot.name,
                "finding": "open_blocker",
                "detail": bot.paused_reason.clone().unwrap_or_else(|| "the bot is paused".into()),
                "rule": "a paused bot is waiting for something; the reason says what",
            }));
        }
        // A shell-capable bot on the real host.
        let toolsets = bot.toolsets.to_lowercase();
        if toolsets.contains("shell") && sandbox_mode == "trusted_local" {
            findings.push(json!({
                "bot": bot.name,
                "finding": "shell_capable_on_the_real_host",
                "detail": "the bot can run shell commands and the host is not enforcing a sandbox",
                "rule": "a shell-capable bot needs an enforced sandbox, not a trusted local host",
            }));
        }
        // A missing journal: the bot has never recorded an event.
        let events = state
            .bots()
            .bot_events(&bot.id, 1)
            .await
            .unwrap_or_default();
        if events.is_empty() {
            findings.push(json!({
                "bot": bot.name,
                "finding": "missing_journal",
                "detail": "the bot has no recorded events",
                "rule": "a bot that has never recorded anything cannot be audited",
            }));
        }
        // Over-frequent routines: a routine that runs far more often than it should.
        for routine in state
            .store
            .list_bot_routines(&bot.name)
            .await
            .unwrap_or_default()
        {
            if routine.runs > 1_000 {
                findings.push(json!({
                    "bot": routine.bot_name,
                    "finding": "over_frequent_routine",
                    "detail": format!("the routine `{}` has run {} times", routine.name, routine.runs),
                    "rule": "a routine that has run more than a thousand times is usually a loop",
                }));
            }
        }
    }

    // An unusable sandbox backend.
    if !sandbox_available && sandbox_mode != "trusted_local" {
        findings.push(json!({
            "bot": Value::Null,
            "finding": "unusable_sandbox_backend",
            "detail": format!(
                "the host reports no usable sandbox backend: {}",
                phoenix_sandbox::detect().reason.clone().unwrap_or_default()
            ),
            "rule": "the configured sandbox mode needs a backend the host does not have",
        }));
    }

    Json(json!({
        "data": findings,
        "bots": bots.len(),
        "sandbox": {
            "mode": sandbox_mode,
            "available": sandbox_available,
            "reason": phoenix_sandbox::detect().reason.clone().unwrap_or_default(),
        },
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ListSwarmsQuery {
    goal_id: Option<String>,
    state: Option<String>,
    limit: Option<usize>,
}

async fn list_swarms(state: ScopedAppState, Query(query): Query<ListSwarmsQuery>) -> Response {
    let goal_id = match query.goal_id.as_deref() {
        Some(raw) => match raw.parse::<GoalId>() {
            Ok(goal_id) => Some(goal_id),
            Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
        },
        None => None,
    };
    match state
        .swarms()
        .list_swarms(goal_id, query.state.as_deref(), query.limit.unwrap_or(200))
        .await
    {
        Ok(rows) => {
            Json(json!({"data": rows.iter().map(swarm_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

async fn get_swarm(state: ScopedAppState, Path(swarm_id): Path<String>) -> Response {
    let swarm = match swarm_or_404(&state, &swarm_id).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let members = match state.swarms().list_swarm_members(&swarm.id).await {
        Ok(members) => members,
        Err(error) => return phoenix_error(error),
    };
    let mut member_json = Vec::new();
    for member in &members {
        let bot = state.bots().get_bot(&member.bot_id).await.ok().flatten();
        member_json.push(json!({
            "bot_id": member.bot_id,
            "name": bot.as_ref().map(|bot| bot.name.clone()),
            "role": member.role.clone().or_else(|| bot.as_ref().map(|bot| bot.role.clone())),
            "state": bot.as_ref().map(|bot| bot.state.clone()),
            "paused": bot.as_ref().is_some_and(|bot| bot.paused_reason.is_some()),
            "joined_at": member.joined_at,
        }));
    }
    let tasks = match state.swarms().list_swarm_tasks(&swarm.id).await {
        Ok(tasks) => tasks,
        Err(error) => return phoenix_error(error),
    };
    let mut by_state: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut assigned: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    for task in &tasks {
        *by_state.entry(task.task.state.clone()).or_insert(0) += 1;
        if let Some(bot_id) = &task.assigned_bot {
            *assigned.entry(bot_id.clone()).or_insert(0) += 1;
        }
    }
    Json(json!({
        "data": swarm_json(&swarm),
        "members": member_json,
        "tasks": {
            "total": tasks.len(),
            "by_state": by_state,
            "assigned_by_bot": assigned.into_iter().map(|(bot_id, count)| json!({"bot_id": bot_id, "count": count})).collect::<Vec<_>>(),
        }
    }))
    .into_response()
}

async fn start_swarm(state: ScopedAppState, Path(swarm_id): Path<String>) -> Response {
    match state.swarms().start_swarm(&swarm_id, ACTOR).await {
        Ok((swarm, assigned)) => Json(json!({
            "data": swarm_json(&swarm),
            "assigned_tasks": assigned,
        }))
        .into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn pause_swarm(
    state: ScopedAppState,
    Path(swarm_id): Path<String>,
    Json(input): Json<OptionalReason>,
) -> Response {
    match state
        .swarms()
        .transition_swarm_state(
            &swarm_id,
            SwarmState::Paused,
            ACTOR,
            input.trimmed().as_deref(),
        )
        .await
    {
        Ok(swarm) => Json(json!({"data": swarm_json(&swarm)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn resume_swarm(state: ScopedAppState, Path(swarm_id): Path<String>) -> Response {
    match state
        .swarms()
        .transition_swarm_state(&swarm_id, SwarmState::Running, ACTOR, None)
        .await
    {
        Ok(swarm) => Json(json!({"data": swarm_json(&swarm)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn cancel_swarm(
    state: ScopedAppState,
    Path(swarm_id): Path<String>,
    Json(input): Json<OptionalReason>,
) -> Response {
    match state
        .swarms()
        .transition_swarm_state(
            &swarm_id,
            SwarmState::Cancelled,
            ACTOR,
            input.trimmed().as_deref(),
        )
        .await
    {
        Ok(swarm) => Json(json!({"data": swarm_json(&swarm)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn add_swarm_member(
    state: ScopedAppState,
    Path(swarm_id): Path<String>,
    Json(input): Json<SwarmMemberInput>,
) -> Response {
    match state
        .swarms()
        .add_swarm_member(&swarm_id, &input.bot_id, input.role.as_deref(), ACTOR)
        .await
    {
        Ok(member) => (
            StatusCode::CREATED,
            Json(json!({
                "data": {
                    "swarm_id": member.swarm_id,
                    "bot_id": member.bot_id,
                    "role": member.role,
                    "state": member.state,
                    "joined_at": member.joined_at,
                }
            })),
        )
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn remove_swarm_member(
    state: ScopedAppState,
    Path((swarm_id, bot_id)): Path<(String, String)>,
) -> Response {
    match state.swarms().remove_swarm_member(&swarm_id, &bot_id).await {
        Ok(()) => Json(json!({"data": true})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn swarm_events(
    state: ScopedAppState,
    Path(swarm_id): Path<String>,
    Query(query): Query<LimitQuery>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id).await {
        return response;
    }
    match state
        .swarms()
        .swarm_events(&swarm_id, query.limit.unwrap_or(100))
        .await
    {
        Ok(rows) => {
            Json(json!({"data": rows.iter().map(event_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

async fn swarm_messages(
    state: ScopedAppState,
    Path(swarm_id): Path<String>,
    Query(query): Query<LimitQuery>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id).await {
        return response;
    }
    match state
        .agent_messages()
        .list_agent_messages(Some(&swarm_id), None, query.limit.unwrap_or(100))
        .await
    {
        Ok(rows) => {
            Json(json!({"data": rows.iter().map(message_json).collect::<Vec<_>>()})).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwarmMessageRequest {
    from: String,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    topic: Option<String>,
    #[serde(default)]
    kind: Option<String>,
    message: String,
    #[serde(default)]
    correlation_id: Option<String>,
    #[serde(default)]
    payload: Option<Value>,
}

async fn post_swarm_message(
    state: ScopedAppState,
    Path(swarm_id): Path<String>,
    Json(input): Json<SwarmMessageRequest>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id).await {
        return response;
    }
    let sender = match resolve_bot_id(&state, &input.from).await {
        Ok(sender) => sender,
        Err(response) => return response,
    };
    let recipient = match input.to.as_deref() {
        Some(reference) => match resolve_bot_id(&state, reference).await {
            Ok(recipient) => Some(recipient),
            Err(response) => return response,
        },
        None => None,
    };
    match state
        .agent_messages()
        .send_agent_message(
            Some(&swarm_id),
            input.topic.as_deref(),
            &sender,
            recipient.as_deref(),
            input.kind.as_deref(),
            &input.message,
            input.payload.as_ref(),
            input.correlation_id.as_deref(),
        )
        .await
    {
        Ok(row) => (
            StatusCode::CREATED,
            Json(json!({"data": message_json(&row)})),
        )
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn swarm_tasks(state: ScopedAppState, Path(swarm_id): Path<String>) -> Response {
    let swarm = match swarm_or_404(&state, &swarm_id).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let tasks = match state.swarms().list_swarm_tasks(&swarm.id).await {
        Ok(tasks) => tasks,
        Err(error) => return phoenix_error(error),
    };
    let data = tasks
        .into_iter()
        .map(|swarm_task| {
            let task = swarm_task.task;
            json!({
                "id": task.id,
                "title": task.title,
                "role": task.role,
                "state": task.state,
                "attempts": task.attempts,
                "max_attempts": task.max_attempts,
                "assigned_bot": swarm_task.assigned_bot,
                "owner_agent": task.owner_agent,
                "updated_at": task.updated_at,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

/// Inspect the workflow graph of the tasks this swarm owns.
///
/// The report is scoped to the swarm's explicit task assignments, so it shows the shape of the
/// work this swarm is responsible for rather than the whole goal plan.
async fn swarm_graph(state: ScopedAppState, Path(swarm_id): Path<String>) -> Response {
    let swarm = match swarm_or_404(&state, &swarm_id).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let tasks = match state.swarms().list_swarm_tasks(&swarm.id).await {
        Ok(tasks) => tasks,
        Err(error) => return phoenix_error(error),
    };
    if tasks.is_empty() {
        return api_error(
            StatusCode::CONFLICT,
            "swarm has no assigned tasks to inspect",
        );
    }
    let goal_id = match swarm.goal_id.parse::<GoalId>() {
        Ok(id) => id,
        Err(_) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "swarm has an invalid goal",
            );
        }
    };
    let owned = tasks
        .iter()
        .map(|swarm_task| swarm_task.task.id.clone())
        .collect::<std::collections::HashSet<_>>();
    let all_edges = match state.tasks().list_goal_task_dependency_edges(goal_id).await {
        Ok(edges) => edges,
        Err(error) => return phoenix_error(error),
    };
    // Only edges whose two endpoints belong to this swarm describe the swarm's own workflow.
    let edges = all_edges
        .into_iter()
        .filter(|(task_id, depends_on)| owned.contains(task_id) && owned.contains(depends_on))
        .collect::<Vec<_>>();
    let all_routes = match state.tasks().list_goal_task_routes(goal_id).await {
        Ok(routes) => routes,
        Err(error) => return phoenix_error(error),
    };
    let routes = all_routes
        .into_iter()
        .filter(|route| owned.contains(&route.source) && owned.contains(&route.target))
        .collect::<Vec<_>>();
    let graph_rows = tasks
        .iter()
        .map(|swarm_task| phoenix_storage::TaskGraphRow {
            id: swarm_task.task.id.clone(),
            title: swarm_task.task.title.clone(),
            role: swarm_task.task.role.clone(),
            state: swarm_task.task.state.clone(),
            assigned_bot: swarm_task.assigned_bot.clone(),
            attempts: swarm_task.task.attempts,
        })
        .collect::<Vec<_>>();
    match phoenix_orchestrator::inspect_goal_plan(&graph_rows, &edges, &routes) {
        Ok(graph) => Json(json!({
            "swarm_id": swarm.id,
            "goal_id": swarm.goal_id,
            "nodes": graph.nodes,
            "edges": graph.edges,
            "workflow": graph.analysis,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::UNPROCESSABLE_ENTITY, error.public_message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router;
    use axum::body::{Body, to_bytes};
    use http::Request;
    use phoenix_config::Config;
    use phoenix_models::build_router;
    use phoenix_storage::Store;
    use phoenix_tools::ToolRegistry;
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[tokio::test]
    async fn the_bot_doctor_and_the_template_scanner_report_what_is_wrong() {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        // A trusted local host does not enforce a sandbox, so a shell-capable bot is
        // exactly what the doctor must report.
        config.security.process_sandbox = phoenix_core::ProcessSandboxMode::TrustedLocal;
        let models = build_router(&config, None, None).unwrap();
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = router(store.clone(), config, models, tools);

        // A bot that has recorded nothing is reported by the doctor.
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/bots")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"name":"shell-worker","role":"general","toolsets":["shell_exec"]}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let bot: Value = serde_json::from_slice(&body).unwrap();
        let bot_id = bot["data"]["id"].as_str().unwrap();

        let response = app
            .clone()
            .oneshot(
                Request::get("/api/bots/doctor")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        let findings = body["data"].as_array().expect("the findings are listed");
        assert!(
            findings
                .iter()
                .any(|finding| finding["finding"] == "shell_capable_on_the_real_host")
        );

        // A template that holds a secret is refused at the door, and the refusal names
        // the field rather than repeating the value.
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/bots/template/import")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"name":"leaky","soul":"the key is sk-abcdefghijklmnop"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["imported"], false);
        assert_eq!(body["scan"]["clean"], false);
        let rendered = serde_json::to_string(&body).unwrap();
        assert!(!rendered.contains("abcdefghijklmnop"));

        // The export of a clean bot carries the template.
        let response = app
            .oneshot(
                Request::get(format!("/api/bots/{bot_id}/template"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
                .unwrap();
        assert_eq!(body["exported"], true);
        assert_eq!(body["template"]["name"], "shell-worker");
    }
}
