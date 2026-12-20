use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Json, Router};
use phoenix_core::{Budget, BudgetSnapshot, GoalId};
use phoenix_orchestrator::delegation_policy::{
    BatchAdmission, BatchLifecycle, BotDelegationPolicies, DelegationPolicy, DelegationRefusal,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/subagents/batches",
            get(list_batches).post(create_batch),
        )
        .route("/api/subagents/batches/{batch_id}/tasks", get(batch_tasks))
        .route(
            "/api/subagents/batches/{batch_id}/tasks/{task_id}",
            patch(update_batch_task),
        )
        .route(
            "/api/subagents/batches/{batch_id}/state",
            patch(update_batch_state),
        )
}

#[derive(Debug, Deserialize)]
pub struct CreateBatchRequest {
    pub prompts: Vec<String>,
    #[serde(default)]
    pub goal_id: Option<String>,
    #[serde(default)]
    pub budget: Option<serde_json::Value>,
    /// The bot delegating this batch. When present, its delegation policy is
    /// resolved from the bot record and enforced before anything is written.
    #[serde(default)]
    pub bot_id: Option<String>,
    /// An existing batch this create retries. A terminal batch is refused
    /// before any policy limit, so a cancelled batch is never recreated.
    #[serde(default)]
    pub retry_of: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TaskUpdateRequest {
    pub state: String,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BatchStateRequest {
    pub state: String,
    #[serde(default)]
    pub worker_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct BatchQuery {
    state: Option<String>,
    limit: Option<usize>,
}

async fn create_batch(
    State(state): State<AppState>,
    Json(body): Json<CreateBatchRequest>,
) -> Response {
    let goal_id = match body.goal_id.as_deref() {
        Some(raw) => match GoalId::from_str(raw) {
            Ok(id) => Some(id),
            Err(_) => {
                return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "invalid goal id")
            }
        },
        None => None,
    };
    // The terminal batch is checked before any policy limit: a cancelled or
    // failed batch is never recreated, even by a bot with headroom.
    let existing = match existing_batch_lifecycle(&state, body.retry_of.as_deref()).await {
        Ok(existing) => existing,
        Err(response) => return response,
    };
    if let Some(lifecycle) = existing.filter(|lifecycle| lifecycle.is_terminal()) {
        return refusal_response(DelegationRefusal::TerminalBatch { state: lifecycle });
    }
    if let Some(bot_id) = body.bot_id.as_deref() {
        if let Err(response) = admit_delegation(&state, bot_id, existing, body.prompts.len()).await
        {
            return response;
        }
    }
    let budget = body.budget.map(|value| value.to_string());
    match state
        .store
        .create_subagent_batch(goal_id, &body.prompts, budget.as_deref())
        .await
    {
        Ok(batch) => (
            StatusCode::CREATED,
            Json(json!({"data": batch_json(&batch)})),
        )
            .into_response(),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

/// The persisted lifecycle of the batch a create retries, if one was named.
async fn existing_batch_lifecycle(
    state: &AppState,
    retry_of: Option<&str>,
) -> Result<Option<BatchLifecycle>, Response> {
    let Some(batch_id) = retry_of else {
        return Ok(None);
    };
    match state.store.get_subagent_batch(batch_id).await {
        Ok(Some(batch)) => BatchLifecycle::parse(&batch.state)
            .map(Some)
            .ok_or_else(|| {
                phoenix_api_kernel::api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("batch `{batch_id}` has unknown state `{}`", batch.state),
                )
            }),
        Ok(None) => Err(phoenix_api_kernel::api_error(
            StatusCode::NOT_FOUND,
            format!("batch `{batch_id}` not found"),
        )),
        Err(error) => Err(phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        )),
    }
}

/// Enforce the named bot's delegation policy before a batch row is created.
///
/// The policy is declared in the bot record's `metadata.delegation` object:
/// `{"can_delegate": bool, "max_children": u32, "budget": <phoenix Budget>}`.
/// A bot without a declaration may not delegate (fail closed), and a malformed
/// declaration is refused rather than defaulted to allow.
async fn admit_delegation(
    state: &AppState,
    bot_id: &str,
    existing: Option<BatchLifecycle>,
    requested_children: usize,
) -> Result<(), Response> {
    let bot_id = bot_id.trim();
    if bot_id.is_empty() {
        return Err(refusal_response(DelegationRefusal::InvalidBotId));
    }
    let bot = match state.store.get_bot(bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => {
            return Err(phoenix_api_kernel::api_error(
                StatusCode::NOT_FOUND,
                format!("bot `{bot_id}` not found"),
            ))
        }
        Err(error) => {
            return Err(phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            ))
        }
    };
    let policy = delegation_policy_from_metadata(bot.metadata.as_deref()).map_err(|message| {
        phoenix_api_kernel::api_error(StatusCode::UNPROCESSABLE_ENTITY, message)
    })?;
    let active_children = match active_child_runs(state, &bot.id).await {
        Ok(active) => active,
        Err(error) => {
            return Err(phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            ))
        }
    };
    let spent = match bot_usage_snapshot(state, &bot.id).await {
        Ok(spent) => spent,
        Err(error) => {
            return Err(phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            ))
        }
    };
    let admission = BatchAdmission {
        bot_id: bot.id.clone(),
        existing,
        active_children,
        // The request is never truncated: a batch larger than the headroom is
        // refused with its full size, not clamped down to what fits.
        requested_children: u32::try_from(requested_children).unwrap_or(u32::MAX),
        spent,
    };
    BotDelegationPolicies::new()
        .with(bot.id, policy)
        .map_err(refusal_response)?
        .admit(&admission)
        .map_err(refusal_response)
}

fn delegation_policy_from_metadata(metadata: Option<&str>) -> Result<DelegationPolicy, String> {
    let Some(raw) = metadata else {
        return Ok(DelegationPolicy::disabled());
    };
    let parsed: Value = serde_json::from_str(raw)
        .map_err(|error| format!("bot metadata is invalid JSON: {error}"))?;
    let Some(object) = parsed.as_object() else {
        return Err("bot metadata is not a JSON object".into());
    };
    let Some(declared) = object.get("delegation") else {
        return Ok(DelegationPolicy::disabled());
    };
    let Some(declared) = declared.as_object() else {
        return Err("bot metadata.delegation must be a JSON object".into());
    };
    let can_delegate = match declared.get("can_delegate") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err("bot metadata.delegation.can_delegate must be a boolean".into()),
    };
    let max_children = match declared.get("max_children") {
        None => 0,
        Some(value) => match value.as_u64().and_then(|value| u32::try_from(value).ok()) {
            Some(value) => value,
            None => return Err("bot metadata.delegation.max_children must be a u32".into()),
        },
    };
    let budget = match declared.get("budget") {
        None => Budget::default(),
        Some(value) => serde_json::from_value::<Budget>(value.clone())
            .map_err(|error| format!("bot metadata.delegation.budget is invalid: {error}"))?,
    };
    Ok(DelegationPolicy {
        can_delegate,
        max_children,
        budget,
    })
}

/// Child runs the bot already has outstanding, across all of its batches.
///
/// A child run is an active run with a parent run whose agent is this bot (the
/// orchestrator records the bot id as the agent of every delegated child).
async fn active_child_runs(state: &AppState, bot_id: &str) -> phoenix_core::Result<u32> {
    let runs = state.store.list_active_runs().await?;
    let active = runs
        .iter()
        .filter(|run| run.parent_run_id.is_some() && run.agent_id.as_deref() == Some(bot_id))
        .count();
    Ok(u32::try_from(active).unwrap_or(u32::MAX))
}

/// The bot's measured delegation spend for the admission budget check.
async fn bot_usage_snapshot(
    state: &AppState,
    bot_id: &str,
) -> phoenix_core::Result<BudgetSnapshot> {
    let totals = state.store.bot_usage_totals(bot_id).await?;
    Ok(BudgetSnapshot {
        input_tokens: measured(totals.input_tokens),
        output_tokens: measured(totals.output_tokens),
        cost_micros: measured(totals.cost_micros),
        reserved_cost_micros: 0,
        // A negative persisted cost is not a measurement: it cannot be proven
        // within any budget, so it fails closed as indeterminate.
        cost_indeterminate: totals.cost_micros < 0,
        steps: 0,
        tool_calls: 0,
        elapsed_ms: 0,
    })
}

/// Map a persisted counter to `u64`. A negative value is not a measurement;
/// it becomes the maximum so every capped check refuses instead of admitting.
fn measured(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// Render a typed refusal: state conflicts are 409, an unprocessable policy
/// or budget is 422. The message names the cap, active count and full request.
fn refusal_response(refusal: DelegationRefusal) -> Response {
    let status = match &refusal {
        DelegationRefusal::TerminalBatch { .. }
        | DelegationRefusal::ChildCapReached { .. }
        | DelegationRefusal::ChildCountOverflow { .. } => StatusCode::CONFLICT,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    };
    phoenix_api_kernel::api_error(status, refusal.to_string())
}

async fn list_batches(State(state): State<AppState>, Query(query): Query<BatchQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state
        .store
        .list_subagent_batches(query.state.as_deref(), limit)
        .await
    {
        Ok(batches) => Json(json!({
            "data": batches.iter().map(batch_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn batch_tasks(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
    Query(query): Query<BatchQuery>,
) -> Response {
    if state
        .store
        .get_subagent_batch(&batch_id)
        .await
        .ok()
        .flatten()
        .is_none()
    {
        return phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "batch not found");
    }
    match state
        .store
        .list_subagent_batch_tasks(&batch_id, query.limit.unwrap_or(200))
        .await
    {
        Ok(tasks) => Json(json!({
            "data": tasks.iter().map(task_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn update_batch_task(
    State(state): State<AppState>,
    Path((batch_id, task_id)): Path<(String, String)>,
    Json(body): Json<TaskUpdateRequest>,
) -> Response {
    let changed = match body.state.as_str() {
        "running" => {
            state
                .store
                .set_subagent_batch_task_running(&task_id, &batch_id)
                .await
        }
        "completed" => {
            state
                .store
                .complete_subagent_batch_task(
                    &task_id,
                    &batch_id,
                    body.result.as_deref().unwrap_or(""),
                    false,
                    None,
                )
                .await
        }
        "failed" => {
            state
                .store
                .complete_subagent_batch_task(
                    &task_id,
                    &batch_id,
                    body.result.as_deref().unwrap_or(""),
                    true,
                    body.error.as_deref(),
                )
                .await
        }
        "cancelled" => {
            state
                .store
                .cancel_subagent_batch_task(&task_id, &batch_id)
                .await
        }
        _ => return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, "unknown task state"),
    };
    match changed {
        Ok(true) => Json(json!({"updated": true})).into_response(),
        Ok(false) => {
            phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "task not found or not pending")
        }
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn update_batch_state(
    State(state): State<AppState>,
    Path(batch_id): Path<String>,
    Json(body): Json<BatchStateRequest>,
) -> Response {
    match state
        .store
        .set_subagent_batch_state(&batch_id, &body.state, body.worker_id.as_deref())
        .await
    {
        Ok(true) => Json(json!({"updated": true})).into_response(),
        Ok(false) => phoenix_api_kernel::api_error(StatusCode::NOT_FOUND, "batch not found"),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

fn batch_json(batch: &phoenix_storage_surrealdb::batches::SubagentBatch) -> Value {
    json!({
        "id": batch.id,
        "goal_id": batch.goal_id,
        "worker_id": batch.worker_id,
        "state": batch.state,
        "task_count": batch.task_count,
        "completed": batch.completed,
        "failed": batch.failed,
        "cancelled": batch.cancelled,
        "budget": batch.budget_json,
        "created_at": batch.created_at,
        "started_at": batch.started_at,
        "ended_at": batch.ended_at,
    })
}

fn task_json(task: &phoenix_storage_surrealdb::batches::SubagentBatchTask) -> Value {
    json!({
        "id": task.id,
        "batch_id": task.batch_id,
        "state": task.state,
        "result": task.result,
        "error": task.error,
        "created_at": task.created_at,
        "started_at": task.started_at,
        "ended_at": task.ended_at,
    })
}
