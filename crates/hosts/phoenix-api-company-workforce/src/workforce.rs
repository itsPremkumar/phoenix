use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use futures_util::StreamExt;
use phoenix_core::{BotState, Budget, GoalId, GoalState, SwarmState, TaskId};
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::{
    AgentMessageRow, BotPatch, BotRow, GoalRow, SwarmBudget, SwarmRepository, SwarmStrategy,
    SwarmTaskRow, TaskRepository, TaskRow, WorkforceEventRow,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::str::FromStr;

use crate::{api_error, phoenix_error, AppState, ScopedAppState};

const ACTOR: &str = "operator";

/// Hard ceiling for every `?limit=` in this crate. One rule, applied by
/// [`resolved_limit`]: an absent limit takes the route's own default, a
/// malformed one is refused by the `Query` extractor (400), and a valid one is
/// clamped to `1..=MAX_QUERY_LIMIT` instead of reaching a repository raw.
pub(crate) const MAX_QUERY_LIMIT: usize = 500;

/// Default window for one swarm-blackboard read
/// (`GET /api/swarms/{swarm_id}/messages`). The frontend copy
/// (`SWARM_MESSAGE_WINDOW` in `frontend/src/lib/teamops.ts`) must state this
/// same number; `frontend/tests/unit/teamops.test.mjs` pins the two together.
pub(crate) const SWARM_MESSAGES_DEFAULT_LIMIT: usize = 100;

/// The one query-limit rule shared by every list route in this crate.
pub(crate) fn resolved_limit(requested: Option<usize>, default: usize) -> usize {
    requested.unwrap_or(default).clamp(1, MAX_QUERY_LIMIT)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/bots", get(list_bots).post(create_bot))
        .route("/api/bots/forge", post(create_bot))
        .route("/api/bots/forge/auto", post(auto_forge_bot))
        .route("/api/workers", get(list_workers))
        .route("/api/bots/doctor", get(bot_doctor))
        .route(
            "/api/bots/kill-switch",
            get(get_kill_switch).post(set_kill_switch),
        )
        .route(
            "/api/bots/{bot_id}",
            get(get_bot).patch(patch_bot).delete(delete_bot),
        )
        .route(
            "/api/bots/{bot_id}/memory",
            get(bot_memory).delete(clear_bot_memory),
        )
        .route("/api/bots/{bot_id}/archive", post(archive_bot))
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
            "/api/swarms/{swarm_id}/tasks/{task_id}/checkpoints",
            post(record_swarm_task_checkpoint),
        )
        .route(
            "/api/swarms/{swarm_id}/tasks/{task_id}/reassign",
            post(reassign_swarm_task),
        )
        .route(
            "/api/swarms/{swarm_id}/tasks/{task_id}/salvage",
            post(salvage_swarm_task),
        )
        .route(
            "/api/swarms/{swarm_id}/messages",
            get(swarm_messages).post(post_swarm_message),
        )
        .route("/api/swarms/{swarm_id}/tasks", get(swarm_tasks))
        .route("/api/swarms/{swarm_id}/graph", get(swarm_graph))
        .route("/api/swarms/{swarm_id}/plan", get(get_swarm_plan))
        .route(
            "/api/swarms/{swarm_id}/plan/proposals",
            post(propose_swarm_plan),
        )
        .route(
            "/api/swarms/{swarm_id}/plan/proposals/{revision_id}/review",
            post(review_swarm_plan),
        )
}

fn bot_json(row: &BotRow) -> Value {
    phoenix_bot::bot_json(row)
}

fn swarm_json(row: &phoenix_storage_surrealdb::SwarmRow) -> Value {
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
        "member_limit": phoenix_storage_surrealdb::MAX_SWARM_MEMBERS,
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

pub(crate) async fn swarm_view_tasks(
    state: &AppState,
    principal: &Principal,
    row: &phoenix_storage_surrealdb::SwarmRow,
    goal_id: GoalId,
) -> phoenix_core::Result<Vec<SwarmTaskRow>> {
    let assigned = swarm_repository(state, principal)
        .list_swarm_tasks(&row.id)
        .await?;
    let mut goal_tasks = HashMap::new();
    swarm_view_tasks_from(state, principal, row, goal_id, assigned, &mut goal_tasks).await
}

/// Picks the task rows one swarm projects from an assignment read already made:
/// its own assignments when it has any, otherwise the goal's task list while
/// the swarm is still planning. The planning fallback is cached by goal id, so
/// a page of swarms bound to one goal reads that list at most once.
async fn swarm_view_tasks_from(
    state: &AppState,
    principal: &Principal,
    row: &phoenix_storage_surrealdb::SwarmRow,
    goal_id: GoalId,
    assigned: Vec<SwarmTaskRow>,
    goal_tasks: &mut HashMap<String, Vec<SwarmTaskRow>>,
) -> phoenix_core::Result<Vec<SwarmTaskRow>> {
    if !assigned.is_empty() {
        return Ok(assigned);
    }
    if SwarmState::parse(&row.state) != Some(SwarmState::Planning) {
        return Ok(Vec::new());
    }
    if let Some(tasks) = goal_tasks.get(&row.goal_id) {
        return Ok(tasks.clone());
    }
    let tasks = task_repository(state, principal)
        .list_tasks_by_goal(goal_id)
        .await?
        .into_iter()
        .map(|task| SwarmTaskRow {
            task,
            assigned_bot: None,
        })
        .collect::<Vec<_>>();
    goal_tasks.insert(row.goal_id.clone(), tasks.clone());
    Ok(tasks)
}

pub(crate) fn task_repository(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn TaskRepository> {
    state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&crate::memory_owner_for_principal(principal))
}

fn swarm_progress_json(tasks: &[SwarmTaskRow]) -> Value {
    let mut progress = serde_json::Map::new();
    progress.insert("total".into(), json!(tasks.len()));
    for (field, states) in [
        ("completed", &["completed"][..]),
        ("running", &["running", "verifying"][..]),
        (
            "pending",
            &["pending", "ready", "waiting_dependency", "retrying"][..],
        ),
        ("failed", &["failed", "blocked"][..]),
        ("cancelled", &["cancelled", "skipped"][..]),
    ] {
        let count = tasks
            .iter()
            .filter(|task| states.contains(&task.task.state.as_str()))
            .count();
        progress.insert(field.into(), json!(count));
    }
    Value::Object(progress)
}

fn swarm_task_summary(tasks: &[SwarmTaskRow]) -> Value {
    let mut by_state: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    let mut assigned: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    for task in tasks {
        *by_state.entry(task.task.state.clone()).or_insert(0) += 1;
        if let Some(bot_id) = &task.assigned_bot {
            *assigned.entry(bot_id.clone()).or_insert(0) += 1;
        }
    }
    json!({
        "total": tasks.len(),
        "by_state": by_state,
        "assigned_by_bot": assigned
            .into_iter()
            .map(|(bot_id, count)| json!({"bot_id": bot_id, "count": count}))
            .collect::<Vec<_>>(),
    })
}

fn task_timestamp_millis(raw: Option<&str>) -> Option<i64> {
    let raw = raw?;
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|at| at.timestamp_millis())
}

fn round_seconds(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

fn task_duration_seconds(task: &TaskRow) -> Option<f64> {
    let start = task_timestamp_millis(task.started_at.as_deref())?;
    let end = task_timestamp_millis(task.ended_at.as_deref())?;
    if end < start {
        return None;
    }
    Some(round_seconds((end - start) as f64 / 1000.0))
}

fn task_acceptance(task: &TaskRow) -> (Value, &'static str) {
    let Some(raw) = task
        .acceptance
        .as_deref()
        .map(str::trim)
        .filter(|raw| !raw.is_empty())
    else {
        return (json!([]), "not_required");
    };
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Array(criteria)) if !criteria.is_empty() => {
            (Value::Array(criteria), "unverified")
        }
        _ => (json!([{ "text": raw }]), "unverified"),
    }
}

pub(crate) fn alpha_swarm_task_json(
    task: &TaskRow,
    assigned_bot: Option<&str>,
    dependencies: &[String],
) -> Value {
    let (acceptance_criteria, acceptance_status) = task_acceptance(task);
    let mut row = json!({
        "task_id": task.id.clone(),
        "objective": task.title.clone(),
        "state": task.state.clone(),
        "assigned_worker": assigned_bot,
        "dependencies": dependencies,
        "attempts": task.attempts,
        "max_attempts": task.max_attempts,
        "priority": task.priority,
        "parent_task_id": task.parent_id.clone(),
        "model_override": task.model.clone(),
        "result_summary": task.result.clone(),
        "error_message": task.error.clone(),
        "started_at": task.started_at.clone(),
        "completed_at": task.ended_at.clone(),
        "duration_seconds": task_duration_seconds(task),
        "token_usage": {
            "input_tokens": task.tokens_in,
            "output_tokens": task.tokens_out,
            "total_tokens": task.tokens_in.saturating_add(task.tokens_out),
        },
        "cost_micros": task.cost_micros,
        "acceptance_criteria": acceptance_criteria,
        "acceptance_status": acceptance_status,
    });
    if let Some(description) = task
        .description
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        row["description"] = json!(description);
    }
    if assigned_bot.is_some() {
        row["worker_type"] = json!("permanent_bot");
    }
    row
}

fn alpha_swarm_parallelism(tasks: &[SwarmTaskRow]) -> Value {
    let mut intervals: Vec<(i64, i64)> = Vec::new();
    for task in tasks {
        let Some(start) = task_timestamp_millis(task.task.started_at.as_deref()) else {
            continue;
        };
        let Some(end) = task_timestamp_millis(task.task.ended_at.as_deref()) else {
            continue;
        };
        if end < start {
            continue;
        }
        intervals.push((start, end));
    }
    if intervals.is_empty() {
        return json!({
            "max_concurrent_observed": Value::Null,
            "tasks_with_intervals": 0,
            "tasks_spawned": tasks.len(),
            "flagged": false,
            "state": "unknown",
            "basis": "no task recorded both a start and completion timestamp",
        });
    }
    let mut edges: Vec<(i64, i32)> = Vec::with_capacity(intervals.len() * 2);
    for (start, end) in &intervals {
        edges.push((*start, 1));
        edges.push((*end, -1));
    }
    edges.sort();
    let mut current = 0i32;
    let mut peak = 0i32;
    for (_, delta) in &edges {
        current += *delta;
        peak = peak.max(current);
    }
    let spawned = tasks.len();
    let flagged = spawned > 1 && peak <= 1;
    let state = if flagged { "collapsed" } else { "parallel" };
    json!({
        "max_concurrent_observed": peak,
        "tasks_with_intervals": intervals.len(),
        "tasks_spawned": spawned,
        "flagged": flagged,
        "state": state,
        "basis": "peak overlap of recorded started_at/completed_at intervals; unknown when no task has both",
    })
}

fn alpha_swarm_completion(tasks: &[SwarmTaskRow]) -> Value {
    let spawned = tasks.len();
    let completed = tasks
        .iter()
        .filter(|task| task.task.state == "completed")
        .count();
    let failed = tasks
        .iter()
        .filter(|task| task.task.state == "failed")
        .count();
    let meaningful = tasks
        .iter()
        .filter(|task| task.task.state == "completed")
        .filter(|task| {
            task.task
                .result
                .as_deref()
                .is_some_and(|result| !result.trim().is_empty())
        })
        .count();
    let ratio = if spawned == 0 {
        None
    } else {
        Some((meaningful as f64 / spawned as f64 * 1_000_000.0).round() / 1_000_000.0)
    };
    let has_evidence = completed + failed > 0;
    let flagged = spawned >= 4 && has_evidence && ratio.is_some_and(|ratio| ratio < 0.5);
    let state = if !has_evidence {
        "unknown"
    } else if flagged {
        "spurious"
    } else {
        "ok"
    };
    json!({
        "tasks_spawned": spawned,
        "tasks_completed": completed,
        "tasks_failed": failed,
        "tasks_with_results": meaningful,
        "completion_ratio": ratio,
        "flagged": flagged,
        "state": state,
        "basis": "completed tasks with a non-empty result over spawned tasks; flagged at >=4 spawned with ratio < 0.5 once any task reached a terminal state",
    })
}

pub(crate) fn alpha_swarm_telemetry(tasks: &[SwarmTaskRow]) -> Value {
    let parallelism = alpha_swarm_parallelism(tasks);
    let completion = alpha_swarm_completion(tasks);
    let mut risk: Vec<&str> = Vec::new();
    if parallelism.get("flagged").and_then(Value::as_bool) == Some(true) {
        risk.push("serial_collapse");
    }
    if completion.get("flagged").and_then(Value::as_bool) == Some(true) {
        risk.push("spurious_parallelism");
    }
    json!({
        "parallelism_realised": parallelism,
        "subtask_completion_ratio": completion,
        "risk_signals": risk,
        "unported_signals": [
            "budget_pressure",
            "loop_indicator",
            "tool_instability",
            "information_gain",
            "coordination_overhead",
            "deliberation",
        ],
        "basis": "measured from Phoenix task records; Alpha's budget, loop, tool and deliberation signals have no Phoenix measurement yet",
    })
}

fn alpha_swarm_team(tasks: &[SwarmTaskRow]) -> Value {
    let assigned = tasks
        .iter()
        .filter(|task| task.assigned_bot.is_some())
        .count();
    json!({
        "assigned": assigned,
        "unassigned": tasks.len().saturating_sub(assigned),
        "total": tasks.len(),
        "basis": "counted from the swarm's own task assignments; no specialist match score is recorded",
    })
}

fn alpha_swarm_acceptance(tasks: &[SwarmTaskRow]) -> Value {
    let mut declared = 0usize;
    let mut passed = 0usize;
    let mut failed = 0usize;
    for task in tasks {
        let (criteria, status) = task_acceptance(&task.task);
        let has_criteria = criteria.as_array().is_some_and(|items| !items.is_empty());
        if !has_criteria {
            continue;
        }
        declared += 1;
        match status {
            "passed" => passed += 1,
            "failed" => failed += 1,
            _ => {}
        }
    }
    json!({
        "declared": declared,
        "passed": passed,
        "failed": failed,
        "unverified": declared.saturating_sub(passed + failed),
        "basis": "Phoenix stores declared acceptance text and no gate verdict, so every declared criterion is unverified until a gate records one",
    })
}

fn swarm_budget_value(row: &phoenix_storage_surrealdb::SwarmRow) -> Value {
    row.budget
        .as_deref()
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or(Value::Null)
}

pub(crate) struct AlphaSwarmView {
    pub plan: Value,
    pub legacy: Value,
    pub task_summary: Value,
}

pub(crate) async fn alpha_swarm_view(
    state: &AppState,
    principal: &Principal,
    row: &phoenix_storage_surrealdb::SwarmRow,
) -> phoenix_core::Result<AlphaSwarmView> {
    let goal_id = GoalId::from_str(&row.goal_id)
        .map_err(|error| phoenix_core::PhoenixError::Invalid(error.to_string()))?;
    let goal = task_repository(state, principal)
        .get_goal(goal_id)
        .await?
        .ok_or_else(|| phoenix_core::PhoenixError::NotFound {
            entity: "goal",
            id: row.goal_id.clone(),
        })?;
    let tasks = swarm_view_tasks(state, principal, row, goal_id).await?;
    let dependencies = task_repository(state, principal)
        .list_goal_task_dependency_edges(goal_id)
        .await?;
    Ok(alpha_swarm_view_from(row, &goal, &tasks, &dependencies))
}

struct AlphaSwarmCommon {
    plan_doc: Value,
    objective: String,
    mode: String,
    progress: Value,
    terminal_reason: Value,
    legacy: Value,
}

/// The parts of one swarm's projection every answer shares.
///
/// The list answer returns only [`AlphaSwarmCommon::legacy`], while the
/// per-swarm routes also build a plan from the same goal, mode, progress and
/// terminal reason. Deriving them once keeps the two answers identical.
fn alpha_swarm_common(
    row: &phoenix_storage_surrealdb::SwarmRow,
    goal: &GoalRow,
    tasks: &[SwarmTaskRow],
) -> AlphaSwarmCommon {
    let objective = goal
        .description
        .as_deref()
        .unwrap_or(&goal.title)
        .to_owned();
    let plan_doc: Value = goal
        .plan
        .as_deref()
        .and_then(|plan| serde_json::from_str(plan).ok())
        .unwrap_or(Value::Null);
    let mode = plan_doc
        .get("mode")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| match row.strategy.as_str() {
            "concurrent_workflow" => "parallel".to_owned(),
            "sequential_workflow" => "auto".to_owned(),
            _ => "auto".to_owned(),
        });
    let progress = swarm_progress_json(tasks);
    let terminal_reason = row
        .terminal_reason
        .as_ref()
        .map_or(Value::Null, |reason| json!(reason));
    let mut legacy = swarm_json(row);
    legacy["swarm_id"] = json!(row.id.clone());
    legacy["status"] = json!(row.state.clone());
    legacy["goal"] = json!(objective.clone());
    legacy["objective"] = json!(objective.clone());
    legacy["mode"] = json!(mode.clone());
    legacy["progress"] = progress.clone();
    legacy["quality_score"] = Value::Null;
    legacy["terminal_reason"] = terminal_reason.clone();
    AlphaSwarmCommon {
        plan_doc,
        objective,
        mode,
        progress,
        terminal_reason,
        legacy,
    }
}

fn alpha_swarm_view_from(
    row: &phoenix_storage_surrealdb::SwarmRow,
    goal: &GoalRow,
    tasks: &[SwarmTaskRow],
    dependency_edges: &[(String, String)],
) -> AlphaSwarmView {
    let common = alpha_swarm_common(row, goal, tasks);

    let mut dependencies: HashMap<&str, Vec<String>> = HashMap::new();
    for (task_id, depends_on) in dependency_edges {
        dependencies
            .entry(task_id.as_str())
            .or_default()
            .push(depends_on.clone());
    }
    let mut task_map = serde_json::Map::new();
    for swarm_task in tasks {
        let task_dependencies = dependencies
            .get(swarm_task.task.id.as_str())
            .cloned()
            .unwrap_or_default();
        task_map.insert(
            swarm_task.task.id.clone(),
            alpha_swarm_task_json(
                &swarm_task.task,
                swarm_task.assigned_bot.as_deref(),
                &task_dependencies,
            ),
        );
    }

    let team = alpha_swarm_team(tasks);
    let acceptance = alpha_swarm_acceptance(tasks);
    let telemetry = alpha_swarm_telemetry(tasks);
    let budget = swarm_budget_value(row);

    let mut plan = serde_json::Map::new();
    plan.insert("swarm_id".into(), json!(row.id.clone()));
    plan.insert("status".into(), json!(row.state.clone()));
    plan.insert("state".into(), json!(row.state.clone()));
    plan.insert("goal".into(), json!(common.objective.clone()));
    plan.insert("objective".into(), json!(common.objective.clone()));
    plan.insert("mode".into(), json!(common.mode.clone()));
    plan.insert("tasks".into(), Value::Object(task_map));
    plan.insert("progress".into(), common.progress.clone());
    plan.insert(
        "metrics".into(),
        json!({
            "team": team,
            "acceptance": acceptance,
            "telemetry": telemetry,
        }),
    );
    plan.insert("max_concurrency".into(), json!(row.max_concurrency));
    plan.insert("budget".into(), budget);
    plan.insert("created_at".into(), json!(row.created_at.clone()));
    plan.insert("completed_at".into(), json!(row.ended_at.clone()));
    plan.insert("final_result".into(), json!(row.result.clone()));
    plan.insert("plan_summary".into(), json!(row.plan_summary.clone()));
    plan.insert("terminal_reason".into(), common.terminal_reason.clone());
    plan.insert("quality_score".into(), Value::Null);
    for flag in ["auto_replan", "requires_consensus"] {
        if let Some(value) = common.plan_doc.get(flag).and_then(Value::as_bool) {
            plan.insert(flag.into(), json!(value));
        }
    }

    AlphaSwarmView {
        plan: Value::Object(plan),
        legacy: common.legacy,
        task_summary: swarm_task_summary(tasks),
    }
}

fn event_json(row: &WorkforceEventRow) -> Value {
    phoenix_bot::event_json(row)
}

pub fn alpha_swarm_event_json(event: &WorkforceEventRow) -> Value {
    let payload: Value = serde_json::from_str(&event.payload).unwrap_or(Value::Null);
    let task_id = payload.get("task_id").cloned().unwrap_or(Value::Null);
    let worker = payload
        .get("worker")
        .or_else(|| payload.get("bot_id"))
        .or_else(|| payload.get("assigned_bot"))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "sequence": event.seq,
        "event_type": event.kind.clone(),
        "timestamp": event.created_at.clone(),
        "swarm_id": event.entity_id.clone(),
        "task_id": task_id,
        "worker": worker,
        "message": event.message.clone(),
        "from_state": event.from_state.clone(),
        "to_state": event.to_state.clone(),
        "actor": event.actor.clone(),
        "payload": payload,
        "id": event.id.clone(),
        "seq": event.seq,
        "kind": event.kind.clone(),
        "created_at": event.created_at.clone(),
    })
}

pub async fn alpha_swarm_metrics(
    state: &AppState,
    principal: &Principal,
    row: &phoenix_storage_surrealdb::SwarmRow,
) -> phoenix_core::Result<Value> {
    let view = alpha_swarm_view(state, principal, row).await?;
    let events = swarm_repository(state, principal)
        .swarm_events(&row.id, 500)
        .await?;
    let messages = state
        .agent_messages()
        .list_agent_messages(Some(row.id.as_str()), None, 256)
        .await?;
    let mut topics: Vec<String> = messages
        .iter()
        .filter_map(|message| message.topic.clone())
        .collect();
    topics.sort();
    topics.dedup();
    let metrics = view.plan.get("metrics").cloned().unwrap_or(Value::Null);
    let acceptance = metrics.get("acceptance").cloned().unwrap_or(Value::Null);
    let telemetry = metrics.get("telemetry").cloned().unwrap_or(Value::Null);
    let team = metrics.get("team").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "swarm_id": row.id.clone(),
        "status": row.state.clone(),
        "state": row.state.clone(),
        "progress": view.plan.get("progress").cloned().unwrap_or(Value::Null),
        "acceptance": acceptance,
        "telemetry": telemetry,
        "team": team,
        "budget": {
            "configured": view.plan.get("budget").cloned().unwrap_or(Value::Null),
            "usage_measured": false,
            "basis": "Phoenix records the configured swarm budget but not per-swarm token or tool usage, so no used-versus-limit ratio is reported",
        },
        "messages": {
            "total": messages.len(),
            "topics": topics,
            "bounded": messages.len() == 256,
            "basis": "counted through the configured agent-message repository, which is bound to one owner when the process starts; a multi-owner installation reports only that binding's rows",
        },
        "events": events.len(),
        "events_bounded": events.len() == 500,
        "max_concurrency": row.max_concurrency,
        "terminal_reason": row.terminal_reason.clone(),
    }))
}

/// Reads the goals of one swarm page: one bounded owner-scoped listing covers
/// the whole page, and only a goal outside that window is read individually.
async fn load_page_goals(
    state: &AppState,
    principal: &Principal,
    goal_ids: &[String],
) -> phoenix_core::Result<HashMap<String, GoalRow>> {
    let repository = task_repository(state, principal);
    let wanted = goal_ids
        .iter()
        .map(String::as_str)
        .collect::<std::collections::HashSet<_>>();
    let mut goals = HashMap::with_capacity(goal_ids.len());
    for goal in repository.list_goals(MAX_QUERY_LIMIT).await? {
        if wanted.contains(goal.id.as_str()) {
            goals.insert(goal.id.clone(), goal);
        }
    }
    for goal_id in goal_ids {
        if goals.contains_key(goal_id) {
            continue;
        }
        let id = GoalId::from_str(goal_id)
            .map_err(|error| phoenix_core::PhoenixError::Invalid(error.to_string()))?;
        if let Some(goal) = repository.get_goal(id).await? {
            goals.insert(goal_id.clone(), goal);
        }
    }
    Ok(goals)
}

/// One `/api/swarms` page projected for the list answer.
///
/// The list answer is the legacy projection: it reads each swarm's goal and
/// task set but never the task graph, which only the per-swarm plan view needs.
/// Goals are therefore read once for the whole page, the planning fallback task
/// list at most once per goal, and the per-swarm assignment read keeps the same
/// bounded concurrency as before.
async fn alpha_swarm_page(
    state: &AppState,
    principal: &Principal,
    rows: &[phoenix_storage_surrealdb::SwarmRow],
) -> phoenix_core::Result<Vec<Value>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let goals = load_page_goals(state, principal, &page_goal_ids(rows)).await?;
    let repository = swarm_repository(state, principal);
    let swarm_ids = rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
    let assignments = futures_util::stream::iter(swarm_ids)
        .map(|swarm_id| {
            let repository = repository.clone();
            async move { repository.list_swarm_tasks(&swarm_id).await }
        })
        .buffered(8)
        .collect::<Vec<_>>()
        .await;
    let mut goal_tasks: HashMap<String, Vec<SwarmTaskRow>> = HashMap::new();
    let mut data = Vec::with_capacity(rows.len());
    for (row, assigned) in rows.iter().zip(assignments) {
        let Some(goal) = goals.get(&row.goal_id) else {
            return Err(phoenix_core::PhoenixError::NotFound {
                entity: "goal",
                id: row.goal_id.clone(),
            });
        };
        let goal_id = GoalId::from_str(&row.goal_id)
            .map_err(|error| phoenix_core::PhoenixError::Invalid(error.to_string()))?;
        let tasks =
            swarm_view_tasks_from(state, principal, row, goal_id, assigned?, &mut goal_tasks)
                .await?;
        data.push(alpha_swarm_common(row, goal, &tasks).legacy);
    }
    Ok(data)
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

async fn resolve_bot_id_for_owner(
    state: &AppState,
    reference: &str,
    principal: &Principal,
) -> Result<String, Response> {
    let owner = crate::memory_owner_for_principal(principal);
    let bots = state.bots().scoped_to(&owner);
    if let Some(bot) = bots.get_bot(reference).await.map_err(phoenix_error)? {
        return Ok(bot.id);
    }
    bots.get_bot_by_name(reference)
        .await
        .map_err(phoenix_error)?
        .map(|bot| bot.id)
        .ok_or_else(|| api_error(StatusCode::NOT_FOUND, "bot not found"))
}

/// Resolve a bot reference to its row: the id lookup first, then the name.
///
/// The two reads stay generic so their order and error handling are pinned by
/// a unit test; [`bot_or_404`] binds them to the real repository.
async fn resolve_bot_row<F, N>(by_id: F, by_name: N) -> phoenix_core::Result<Option<BotRow>>
where
    F: std::future::Future<Output = phoenix_core::Result<Option<BotRow>>>,
    N: std::future::Future<Output = phoenix_core::Result<Option<BotRow>>>,
{
    match by_id.await {
        Ok(Some(bot)) => return Ok(Some(bot)),
        Ok(None) => {}
        Err(error) => return Err(error),
    }
    by_name.await
}

pub(crate) async fn bot_or_404(state: &AppState, bot_id: &str) -> Result<BotRow, Response> {
    let bots = state.bots();
    match resolve_bot_row(bots.get_bot(bot_id), bots.get_bot_by_name(bot_id)).await {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "bot not found")),
        Err(error) => Err(phoenix_error(error)),
    }
}

/// Resolve a bot for the authenticated caller's owner scope.
///
/// Uses the same owner-scoped repository as the bot settings routes so a
/// caller never reads or mutates another owner's bot inbox by id or name.
pub(crate) async fn bot_or_404_scoped(
    state: &AppState,
    principal: &Principal,
    bot_id: &str,
) -> Result<BotRow, Response> {
    let owner = crate::memory_owner_for_principal(principal);
    let bots = state.bots().scoped_to(&owner);
    match resolve_bot_row(bots.get_bot(bot_id), bots.get_bot_by_name(bot_id)).await {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "bot not found")),
        Err(error) => Err(phoenix_error(error)),
    }
}

pub async fn swarm_or_404(
    state: &AppState,
    swarm_id: &str,
    principal: &Principal,
) -> Result<phoenix_storage_surrealdb::SwarmRow, Response> {
    match swarm_repository(state, principal).get_swarm(swarm_id).await {
        Ok(Some(swarm)) => Ok(swarm),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "swarm not found")),
        Err(error) => Err(phoenix_error(error)),
    }
}

pub fn swarm_repository(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn SwarmRepository> {
    state
        .swarms()
        .scoped_to(&crate::memory_owner_for_principal(principal))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBotRequest {
    name: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    template: Option<String>,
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

#[derive(Deserialize)]
struct AutoForgeRequest {
    prompt: String,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    department: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

/// The success answer for an auto-forged bot.
///
/// Only what happened is reported: the profile was registered and its memory
/// initialized. No smoke turn was taken, so `smoke_tested` stays false, the
/// step list carries no `smoke_test`, and the forge service's own warning is
/// repeated verbatim - a green probe badge over an untested bot is exactly the
/// claim this payload must not make.
fn auto_forge_success_body(
    bot: &BotRow,
    data: &Value,
    capabilities: usize,
    skills: usize,
    elapsed_seconds: f64,
) -> Value {
    json!({
        "ok": true,
        "name": bot.name,
        "reason": "",
        "alive": true,
        "smoke_tested": false,
        "rolled_back": false,
        "steps": ["spec_synthesis", "duplicate_check", "register_profile", "initialize_memory"],
        "warnings": ["no smoke probe was run; the bot has not yet taken a turn"],
        "rollback_report": [],
        "elapsed_seconds": elapsed_seconds,
        "reply": format!("Successfully forged domain specialist @{} with {} capabilities and {} skills.", bot.name, capabilities, skills),
        "data": data,
        "bot": data,
    })
}

async fn auto_forge_bot(
    State(state): State<AppState>,
    Json(input): Json<AutoForgeRequest>,
) -> Response {
    let started = std::time::Instant::now();
    let spec = phoenix_bot::synthesize_specialist_spec(&input.prompt);
    let department = input
        .department
        .or(spec.department)
        .unwrap_or_else(|| "Engineering".into());
    let model = input.model.or(spec.model);
    let role = input
        .role
        .or(spec.role)
        .unwrap_or_else(|| "Specialist".into());

    if let Ok(Some(_)) = state.bots().get_bot_by_name(&spec.name).await {
        return (
            StatusCode::OK,
            Json(json!({
                "ok": false,
                "name": spec.name,
                "reason": format!("Specialist bot @{} already exists in workforce", spec.name),
                "alive": false,
                "smoke_tested": false,
                "rolled_back": true,
                "steps": ["spec_synthesis", "duplicate_check", "rollback"],
                "warnings": [],
                "rollback_report": ["Refused: bot handle already provisioned"],
                "elapsed_seconds": 0.05,
                "reply": format!("Refused: specialist @{} is already alive.", spec.name),
            })),
        )
            .into_response();
    }

    match state
        .bots()
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: &spec.name,
            display_name: spec.display_name.as_deref(),
            role: &role,
            soul: spec.soul.as_deref(),
            model: model.as_deref(),
            department: Some(&department),
            capabilities: &spec.capabilities,
            toolsets: &spec.toolsets,
            skills: &spec.skills,
            budget: None,
            max_concurrency: 2,
            metadata: Some(&json!({"forged_by": "phoenix.auto_forge", "memory_scope": "bot", "prompt": input.prompt, "at": chrono::Utc::now()})),
            actor: ACTOR,
        })
        .await
    {
        Ok(bot) => {
            let data = bot_json(&bot);
            let elapsed_seconds = round_seconds(started.elapsed().as_secs_f64());
            (
                StatusCode::CREATED,
                Json(auto_forge_success_body(
                    &bot,
                    &data,
                    spec.capabilities.len(),
                    spec.skills.len(),
                    elapsed_seconds,
                )),
            )
                .into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

async fn create_bot(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<CreateBotRequest>,
) -> Response {
    let owner = crate::memory_owner_for_principal(&principal);
    let request = phoenix_bot::ForgeRequest {
        name: input.name.clone(),
        display_name: input.display_name.clone(),
        role: input.role.clone(),
        soul: input.soul.clone(),
        template: input.template.clone(),
        department: input.department.clone(),
        model: input.model.clone(),
        capabilities: input.capabilities.clone(),
        toolsets: input.toolsets.clone(),
        skills: input.skills.clone(),
        budget: input.budget,
        max_concurrency: input.max_concurrency,
        metadata: input.metadata.clone(),
    };
    let result = match state.bot_service_for(&owner).forge(request, ACTOR).await {
        Ok(result) => result,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error),
    };
    let status = if result.ok {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let mut payload = serde_json::to_value(&result).unwrap_or_else(|_| json!({}));
    if let Some(object) = payload.as_object_mut() {
        if let Some(data) = result.data.clone() {
            object.insert("bot".into(), data);
        }
    }
    (status, Json(payload)).into_response()
}

/// Characters of a bot's newest inbox message that the activity projection
/// previews. The full body stays available from the inbox route.
const ACTIVITY_PREVIEW_CHARS: usize = 160;

/// One bot's measured activity, projected by `GET /api/bots?activity=true`.
///
/// Every value comes from a real read; a field the store cannot answer stays
/// `None`/`null` instead of a fabricated zero.
#[derive(Debug, Clone, Default, PartialEq)]
struct BotActivity {
    unread_count: u64,
    last_message_preview: Option<String>,
    last_message_at: Option<i64>,
    last_message_sender: Option<String>,
    last_message_withheld: bool,
    task_stats: Value,
    reputation_score: Option<u32>,
}

/// Merge the activity projection into one roster row.
fn apply_activity_fields(row: &mut Value, activity: Option<&BotActivity>) {
    let (Some(activity), Some(object)) = (activity, row.as_object_mut()) else {
        return;
    };
    object.insert("unread_count".to_owned(), json!(activity.unread_count));
    object.insert(
        "last_message_preview".to_owned(),
        json!(activity.last_message_preview),
    );
    object.insert(
        "last_message_at".to_owned(),
        json!(activity.last_message_at),
    );
    object.insert(
        "last_message_sender".to_owned(),
        json!(activity.last_message_sender),
    );
    object.insert(
        "last_message_withheld".to_owned(),
        json!(activity.last_message_withheld),
    );
    object.insert("task_stats".to_owned(), activity.task_stats.clone());
    object.insert(
        "reputation_score".to_owned(),
        json!(activity.reputation_score),
    );
}

/// Project one inbox message onto the roster's activity fields.
///
/// `redacted` is the body after the configured secrets were redacted. When it
/// differs from the stored body the preview is withheld: the roster must not
/// leak what redaction removed, and the flag explains the null instead of
/// pretending the message carried no text.
fn last_message_activity(
    message: &AgentMessageRow,
    redacted: String,
) -> (Option<String>, Option<i64>, Option<String>, bool) {
    let withheld = redacted != message.content;
    let preview = (!withheld).then(|| {
        message
            .content
            .chars()
            .take(ACTIVITY_PREVIEW_CHARS)
            .collect()
    });
    let at = match chrono::DateTime::parse_from_rfc3339(&message.created_at) {
        Ok(timestamp) => Some(timestamp.timestamp()),
        // A stored stamp this build cannot parse is "not reported", never a
        // guessed time.
        Err(_) => None,
    };
    let sender = Some(message.from_bot.clone()).filter(|sender| !sender.is_empty());
    (preview, at, sender, withheld)
}

/// Read one bot's activity for the roster projection.
///
/// Activity is opt-in and bounded by the list limit. A failed read fails the
/// request: a storage error must never render as "0 unread".
async fn bot_activity(state: &AppState, bot: &BotRow) -> phoenix_core::Result<BotActivity> {
    let unread_count = state.bots().bot_inbox_unread_count(&bot.id).await?;
    let newest = state
        .agent_messages()
        .bot_inbox(&bot.id, false, 1)
        .await?
        .into_iter()
        .next();
    let (last_message_preview, last_message_at, last_message_sender, last_message_withheld) =
        match &newest {
            Some(message) => last_message_activity(
                message,
                redact_profile_text(&state.config, &message.content),
            ),
            None => (None, None, None, false),
        };
    let performance = state
        .bot_service()
        .get_performance(&bot.id)
        .await
        .map_err(phoenix_core::PhoenixError::Internal)?;
    Ok(BotActivity {
        unread_count,
        last_message_preview,
        last_message_at,
        last_message_sender,
        last_message_withheld,
        task_stats: json!({
            "total_runs": performance.total_runs,
            "completed": performance.completed_runs,
            "failed": performance.failed_runs,
            "avg_duration_sec": performance.avg_duration_seconds,
        }),
        reputation_score: performance.reputation_score,
    })
}

#[derive(Deserialize)]
struct ListBotsQuery {
    status: Option<String>,
    department: Option<String>,
    /// Opt-in activity projection (`?activity=true`). Off by default: each
    /// projected bot costs three extra reads.
    activity: Option<bool>,
    limit: Option<usize>,
}

async fn list_bots(State(state): State<AppState>, Query(query): Query<ListBotsQuery>) -> Response {
    let rows = match state
        .store
        .list_bots(
            query.status.as_deref(),
            query.department.as_deref(),
            resolved_limit(query.limit, 200),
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
    let include_activity = query.activity.unwrap_or(false);
    let mut bot_list: Vec<Value> = Vec::with_capacity(rows.len());
    for bot in &rows {
        let mut row = bot_json(bot);
        if include_activity {
            let projection = match bot_activity(&state, bot).await {
                Ok(projection) => projection,
                Err(error) => return phoenix_error(error),
            };
            apply_activity_fields(&mut row, Some(&projection));
        }
        bot_list.push(row);
    }
    Json(json!({
        "bots": bot_list,
        "data": bot_list,
        "count": bot_list.len(),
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

async fn list_workers(state: ScopedAppState, Query(query): Query<WorkerListQuery>) -> Response {
    let limit = resolved_limit(query.limit, 250);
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
            Some(age) if (0..=90_000).contains(&age) => "online",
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
    }))
    .into_response()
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
    let mut val = bot_json(&bot);
    if let Value::Object(ref mut map) = val {
        map.insert("data".to_string(), bot_json(&bot));
        map.insert(
            "usage".to_string(),
            json!({
                "runs": usage.runs,
                "input_tokens": usage.input_tokens,
                "output_tokens": usage.output_tokens,
                "cost_micros": usage.cost_micros,
            }),
        );
        map.insert("unread_messages".to_string(), json!(unread));
    }
    Json(val).into_response()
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

async fn delete_bot(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    match state.bots().delete_bot(&bot_id, ACTOR).await {
        Ok(deleted) => {
            if deleted {
                Json(json!({"deleted": true, "id": bot_id})).into_response()
            } else {
                phoenix_error(phoenix_core::PhoenixError::NotFound {
                    entity: "bot",
                    id: bot_id,
                })
            }
        }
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
    Query(query): Query<LimitQuery>,
) -> Response {
    // The path may carry the bot NAME; the ledger rows are keyed by the
    // resolved record id, so query with that and never the raw path string.
    let bot = match bot_or_404(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    // `?limit=` is declared by the ledger client, so it is honoured here with
    // the same rule as every other list route instead of being silently ignored.
    match state
        .bots()
        .list_bot_profile_revisions(&bot.id, query.resolve(100))
        .await
    {
        Ok(rows) => Json(json!({"data": rows})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn bot_profile_proposals(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Query(query): Query<ProfileProposalQuery>,
) -> Response {
    // Same as revisions: proposals are stored under the bot's record id even
    // when the route is addressed by name.
    let bot = match bot_or_404(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    match state
        .store
        .list_bot_profile_proposals(
            &bot.id,
            query.state.as_deref(),
            resolved_limit(query.limit, 100),
        )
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

async fn archive_bot(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    body: Option<Json<OptionalReason>>,
) -> Response {
    let reason = body
        .and_then(|Json(input)| input.trimmed())
        .unwrap_or_else(|| "archived by the operator".to_string());
    if reason.len() > 8 * 1024 {
        return api_error(StatusCode::BAD_REQUEST, "archive reason exceeds 8 KiB");
    }
    match state.bots().archive_bot(&bot_id, &reason, ACTOR).await {
        Ok(bot) => Json(json!({"data": bot_json(&bot), "archived": true})).into_response(),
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
pub struct LimitQuery {
    pub limit: Option<usize>,
}

impl LimitQuery {
    pub(crate) fn resolve(&self, default: usize) -> usize {
        resolved_limit(self.limit, default)
    }
}

async fn bot_events(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Query(query): Query<LimitQuery>,
) -> Response {
    if let Err(response) = bot_or_404(&state, &bot_id).await {
        return response;
    }
    match state.store.bot_events(&bot_id, query.resolve(100)).await {
        Ok(rows) => {
            let list: Vec<Value> = rows.iter().map(event_json).collect();
            Json(json!({
                "events": list,
                "count": list.len(),
                "data": list,
            }))
            .into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

/// Per-bot pause rows for the kill-switch read: lowercased-name -> why it is
/// stopped. A bot is paused when the store recorded either half of the pause
/// record: `paused_at` (maintained by `pause_bot`/`resume_bot`) or a
/// `paused_reason` (the same condition the bot projection and the dispatchable
/// check use). Reading only `paused_at` left a row the profile calls paused
/// without any kill-switch entry, so the UI could not classify it. A missing
/// reason is reported as an operator pause rather than silently dropped.
fn paused_bots_json(bots: &[BotRow]) -> serde_json::Map<String, Value> {
    let mut paused = serde_json::Map::new();
    for bot in bots
        .iter()
        .filter(|bot| bot.paused_at.is_some() || bot.paused_reason.is_some())
    {
        paused.insert(
            bot.name.to_ascii_lowercase(),
            json!({
                "id": bot.id,
                "reason": bot.paused_reason.clone().unwrap_or_else(|| "paused by an operator".into()),
                "paused_at": bot.paused_at,
            }),
        );
    }
    paused
}

async fn get_kill_switch(State(state): State<AppState>) -> Response {
    let switch = match state.bots().get_kill_switch().await {
        Ok(switch) => switch,
        Err(error) => return phoenix_error(error),
    };
    let bots = match state.bots().list_bots(None, None, 1000).await {
        Ok(bots) => bots,
        Err(error) => return phoenix_error(error),
    };
    let paused_bots = paused_bots_json(&bots);
    let paused_count = paused_bots.len();
    Json(json!({
        "active": switch.active,
        "reason": switch.reason,
        "changed_at": switch.changed_at,
        "global_kill_switch_active": switch.active,
        "paused_bots": paused_bots,
        "paused_count": paused_count,
        "data": {
            "active": switch.active,
            "reason": switch.reason,
            "changed_at": switch.changed_at,
            "paused_bots": paused_bots,
            "paused_count": paused_count,
        }
    }))
    .into_response()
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

#[derive(Deserialize)]
struct DmRequest {
    #[serde(alias = "target", alias = "recipient")]
    to: String,
    /// The canonical field name is `message` (what the DM schema publishes and
    /// the client sends); `content` stays accepted as a compatibility alias.
    #[serde(alias = "content")]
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

/// Refuses a DM a bot addresses to itself.
///
/// The inbox list and the unread count exclude messages whose sender is the
/// bot itself, so a self-DM would be stored but could never appear. Refusing
/// the write keeps the 201 contract honest: success means the message can be
/// seen.
fn self_dm_refusal(sender: &BotRow, recipient_id: &str) -> Option<String> {
    (sender.id == recipient_id).then(|| {
        format!(
            "bot `{}` cannot send a DM to itself: its inbox and unread count exclude its own messages",
            sender.name
        )
    })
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
    if let Some(reason) = self_dm_refusal(&sender, &recipient) {
        return api_error(StatusCode::BAD_REQUEST, reason);
    }
    match state
        .agent_messages()
        .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
            swarm_id: input.swarm_id.as_deref(),
            topic: None,
            from_bot: &sender.id,
            to_bot: Some(&recipient),
            kind: input.kind.as_deref(),
            content: &input.message,
            payload: input.payload.as_ref(),
            correlation_id: input.correlation_id.as_deref(),
        })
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
    principal: Principal,
    Path(bot_id): Path<String>,
    Query(query): Query<InboxQuery>,
) -> Response {
    let bot = match bot_or_404_scoped(&state, &principal, &bot_id).await {
        Ok(b) => b,
        Err(response) => return response,
    };
    let owner = crate::memory_owner_for_principal(&principal);
    let rows = match state
        .agent_messages()
        .scoped_to(&owner)
        .bot_inbox(
            &bot.id,
            query.unread_only.unwrap_or(true),
            resolved_limit(query.limit, 100),
        )
        .await
    {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    let unread = match state
        .bots()
        .scoped_to(&owner)
        .bot_inbox_unread_count(&bot.id)
        .await
    {
        Ok(count) => count,
        Err(error) => return phoenix_error(error),
    };
    let msg_list: Vec<Value> = rows.iter().map(message_json).collect();
    Json(json!({
        "messages": msg_list,
        "data": msg_list,
        "unread_count": unread,
        "count": msg_list.len(),
    }))
    .into_response()
}

/// Which inbox action a per-message route applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InboxAction {
    Read,
    Ack,
}

/// Applies one inbox action for an already-resolved bot.
///
/// Message rows are stored under the bot's durable record id (`bot:<id>`), so
/// this is the one place read and ack choose the owner id - never the raw path
/// handle the caller used.
async fn update_inbox_message(
    messages: &dyn phoenix_storage_surrealdb::AgentMessageRepository,
    bot: &BotRow,
    message_id: &str,
    action: InboxAction,
) -> phoenix_core::Result<AgentMessageRow> {
    match action {
        InboxAction::Read => messages.mark_agent_message_read(message_id, &bot.id).await,
        InboxAction::Ack => messages.ack_agent_message(message_id, &bot.id).await,
    }
}

/// Resolves the path handle exactly like the inbox list, then updates the
/// message for the durable id it names. An unknown bot is a 404 before any
/// message is touched.
async fn inbox_message_action(
    state: &AppState,
    principal: &Principal,
    bot_id: &str,
    message_id: &str,
    action: InboxAction,
) -> Response {
    let bot = match bot_or_404_scoped(state, principal, bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let owner = crate::memory_owner_for_principal(principal);
    let messages = state.agent_messages().scoped_to(&owner);
    match update_inbox_message(messages.as_ref(), &bot, message_id, action).await {
        Ok(row) => Json(json!({"data": message_json(&row)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn read_message(
    State(state): State<AppState>,
    principal: Principal,
    Path((bot_id, message_id)): Path<(String, String)>,
) -> Response {
    inbox_message_action(&state, &principal, &bot_id, &message_id, InboxAction::Read).await
}

/// Default page size for the two per-bot memory lists.
const BOT_MEMORY_DEFAULT_LIMIT: usize = 50;

/// Upper bound for the facts read window; it matches the semantic repository's
/// own `list_semantic` clamp, so a wider window cannot return more rows.
const BOT_MEMORY_MAX_FACT_SCAN: usize = 2_000;

#[derive(Deserialize)]
struct BotMemoryQuery {
    limit: Option<usize>,
    fact_limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearBotMemoryRequest {
    /// Must repeat the bot's id or name: clearing is destructive and the
    /// caller must name what it is clearing.
    confirm: String,
}

struct BotMemoryTarget {
    bot: BotRow,
    scope: phoenix_bot::BotMemoryScope,
    key: String,
    /// `declared` when the profile named a recognized scope, `default` when
    /// the private per-bot scope was derived from the bot id.
    source: &'static str,
}

/// The effective scope, its storage key and where it came from, for one bot
/// profile. The key rule lives in [`phoenix_bot::BotProfile::memory_scope_key`].
fn resolved_bot_memory_scope(
    profile: &phoenix_bot::BotProfile,
) -> (phoenix_bot::BotMemoryScope, String, &'static str) {
    let declared = profile.declared_memory_scope();
    let parsed = declared
        .as_deref()
        .and_then(phoenix_bot::BotMemoryScope::parse_declared);
    let source = if parsed.is_some() {
        "declared"
    } else {
        "default"
    };
    let scope = parsed.unwrap_or_default();
    (scope, profile.memory_scope_key(), source)
}

/// Whether a destructive request named the bot it is about: the exact id, or
/// the name in any case. An empty confirm never matches.
fn confirm_names_bot(confirm: &str, bot_id: &str, bot_name: &str) -> bool {
    let confirm = confirm.trim();
    !confirm.is_empty() && (confirm == bot_id || confirm.eq_ignore_ascii_case(bot_name))
}

/// Resolve a bot for the calling owner and its effective memory scope.
///
/// The scope is the same one a bot-mode turn uses: the declared variant
/// (`bot`, `project:<id>`, `shared:<name>`, `workspace`) or, when none is
/// declared, the private `bot:<id>` default - never the operator's workspace
/// scope by accident.
async fn bot_memory_target(
    state: &AppState,
    principal: &Principal,
    reference: &str,
) -> Result<BotMemoryTarget, Response> {
    let owner = crate::memory_owner_for_principal(principal);
    let bots = state.bots().scoped_to(&owner);
    let bot = match bots.get_bot(reference).await {
        Ok(Some(bot)) => bot,
        Ok(None) => match bots.get_bot_by_name(reference).await {
            Ok(Some(bot)) => bot,
            Ok(None) => return Err(api_error(StatusCode::NOT_FOUND, "bot not found")),
            Err(error) => return Err(phoenix_error(error)),
        },
        Err(error) => return Err(phoenix_error(error)),
    };
    let (scope, key, source) = resolved_bot_memory_scope(&phoenix_bot::profile_from_row(&bot));
    Ok(BotMemoryTarget {
        bot,
        scope,
        key,
        source,
    })
}

fn semantic_fact_json(row: &phoenix_storage_surrealdb::SemanticRow) -> Value {
    json!({
        "id": row.id,
        "scope": row.scope,
        "tier": "semantic",
        "subject": row.subject,
        "predicate": row.predicate,
        "object": row.object,
        "content": row.content,
        "state": row.state,
        "confidence": row.confidence,
        "sources": serde_json::from_str::<Value>(&row.sources).unwrap_or(json!([])),
        "created_at": row.created_at,
        "updated_at": row.updated_at,
        "superseded_by": row.superseded_by,
    })
}

fn is_live_fact_state(state: &str) -> bool {
    matches!(state, "asserted" | "supported" | "active")
}

/// Live semantic facts for one scope. Refuted and superseded rows are history,
/// so the read window widens until `limit` live rows are found instead of
/// letting a page of dead rows hide the live facts behind it.
async fn live_facts(
    repository: &std::sync::Arc<dyn phoenix_storage_surrealdb::MemoryRepository>,
    scope: &str,
    limit: usize,
) -> phoenix_core::Result<Vec<phoenix_storage_surrealdb::SemanticRow>> {
    let mut window = limit;
    loop {
        let rows = repository.list_semantic(scope, window).await?;
        let fetched = rows.len();
        let live: Vec<_> = rows
            .into_iter()
            .filter(|row| is_live_fact_state(&row.state))
            .take(limit)
            .collect();
        if live.len() >= limit || fetched < window || window >= BOT_MEMORY_MAX_FACT_SCAN {
            return Ok(live);
        }
        window = window.saturating_mul(2).min(BOT_MEMORY_MAX_FACT_SCAN);
    }
}

async fn bot_memory(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_id): Path<String>,
    Query(query): Query<BotMemoryQuery>,
) -> Response {
    let target = match bot_memory_target(&state, &principal, &bot_id).await {
        Ok(target) => target,
        Err(response) => return response,
    };
    let memory = state
        .memory
        .for_owner(&crate::memory_owner_for_principal(&principal));
    let limit = resolved_limit(query.limit, BOT_MEMORY_DEFAULT_LIMIT);
    let fact_limit = resolved_limit(query.fact_limit, BOT_MEMORY_DEFAULT_LIMIT);

    let items = match memory.list_all(&target.key, limit).await {
        Ok(items) => items,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    // The count is measured, not inferred from the page: a COUNT failure is
    // an error, never a zero or a page size dressed up as a total.
    let item_count = match memory.count(&target.key).await {
        Ok(count) => count,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    let repository = memory.repository();
    let facts = match live_facts(&repository, &target.key, fact_limit).await {
        Ok(facts) => facts,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    };
    let item_data: Vec<Value> = items
        .iter()
        .map(|item| serde_json::to_value(item).unwrap_or(Value::Null))
        .collect();
    let returned = item_data.len();
    let fact_data: Vec<Value> = facts.iter().map(semantic_fact_json).collect();
    Json(json!({
        "bot": {"id": target.bot.id, "name": target.bot.name},
        "scope": {
            "declared": target.scope.as_declared(),
            "key": target.key,
            "source": target.source,
        },
        "items": {
            "data": item_data,
            "count": item_count,
            "returned": returned,
            "limit": limit,
            "truncated": item_count > returned,
        },
        "facts": {
            "data": fact_data,
            "returned": fact_data.len(),
            "limit": fact_limit,
            "truncated": fact_data.len() == fact_limit,
            "count": Value::Null,
            "count_basis": "not measured: only the returned page and the limit are known",
        },
    }))
    .into_response()
}

async fn clear_bot_memory(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_id): Path<String>,
    Json(input): Json<ClearBotMemoryRequest>,
) -> Response {
    let target = match bot_memory_target(&state, &principal, &bot_id).await {
        Ok(target) => target,
        Err(response) => return response,
    };
    // The operator's workspace memory is never a bot's to clear, even when the
    // bot explicitly declared that scope.
    if target.scope.is_operator_scope() {
        return api_error(
            StatusCode::BAD_REQUEST,
            format!(
                "bot `{}` resolves to the operator workspace scope; it cannot be cleared on the bot's behalf",
                target.bot.name
            ),
        );
    }
    let confirm = input.confirm.trim();
    if !confirm_names_bot(confirm, &target.bot.id, &target.bot.name) {
        return api_error(
            StatusCode::BAD_REQUEST,
            format!(
                "confirm must repeat the bot's id `{}` or name `{}`",
                target.bot.id, target.bot.name
            ),
        );
    }
    let memory = state
        .memory
        .for_owner(&crate::memory_owner_for_principal(&principal));
    let tiers = match memory.clear_scope(&target.key).await {
        Ok(tiers) => tiers,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    let cleared: usize = tiers.iter().map(|(_, count)| count).sum();
    Json(json!({
        "cleared": cleared,
        "tiers": tiers
            .iter()
            .map(|(tier, count)| json!({"tier": tier, "cleared": count}))
            .collect::<Vec<_>>(),
        "scope": target.key,
        "bot": target.bot.id,
        "declared": target.scope.as_declared(),
    }))
    .into_response()
}

async fn ack_message(
    State(state): State<AppState>,
    principal: Principal,
    Path((bot_id, message_id)): Path<(String, String)>,
) -> Response {
    inbox_message_action(&state, &principal, &bot_id, &message_id, InboxAction::Ack).await
}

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
    #[serde(default)]
    goal_id: Option<String>,
    #[serde(default)]
    goal: Option<String>,
    #[serde(default)]
    objective: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    items: Option<Vec<String>>,
    #[serde(default)]
    strategy: SwarmStrategy,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    max_concurrency: Option<u32>,
    #[serde(default)]
    budget: Option<Value>,
    #[serde(default)]
    plan_summary: Option<String>,
    #[serde(default)]
    members: Vec<SwarmMemberInput>,
    #[serde(default)]
    auto_replan: bool,
    #[serde(default)]
    requires_consensus: bool,
    #[serde(default)]
    idempotency_key: Option<String>,
}

async fn create_swarm(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<CreateSwarmRequest>,
) -> Response {
    if input.goal_id.is_none() {
        return create_alpha_swarm(state, principal, input).await;
    }
    if input.goal.is_some()
        || input.objective.is_some()
        || input.items.is_some()
        || input.mode.is_some()
        || input.auto_replan
        || input.requires_consensus
        || input.idempotency_key.is_some()
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "use either the existing goal_id contract or the Alpha goal/items contract, not both",
        );
    }
    let Some(raw_goal_id) = input.goal_id.as_deref() else {
        return api_error(StatusCode::BAD_REQUEST, "goal_id is required");
    };
    let Ok(goal_id) = raw_goal_id.parse::<GoalId>() else {
        return api_error(StatusCode::BAD_REQUEST, "invalid goal id");
    };
    let members: Vec<(String, Option<String>)> = input
        .members
        .into_iter()
        .map(|member| (member.bot_id, member.role))
        .collect();
    let budget = match input.budget {
        Some(value) => match alpha_swarm_budget(value) {
            Ok((budget, _)) => Some(budget),
            Err(error) => return api_error(StatusCode::BAD_REQUEST, &error),
        },
        None => None,
    };
    if state.config.security.plan_lint.trim() == "refuse" {
        if let Some(reason) = lint_refuses(&state, goal_id).await {
            return api_error(StatusCode::CONFLICT, &reason);
        }
    }
    match swarm_repository(&state, &principal)
        .create_swarm(phoenix_storage_surrealdb::SwarmSpec {
            goal_id,
            strategy: input.strategy,
            name: input.name.as_deref(),
            max_concurrency: input.max_concurrency.unwrap_or(1),
            budget: budget.clone(),
            plan_summary: input.plan_summary.as_deref(),
            members: &members,
            actor: ACTOR,
        })
        .await
    {
        Ok(swarm) => {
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

async fn create_alpha_swarm(
    state: AppState,
    principal: Principal,
    input: CreateSwarmRequest,
) -> Response {
    if input.name.is_some() || input.strategy != SwarmStrategy::GoalDag {
        return api_error(
            StatusCode::NOT_IMPLEMENTED,
            "Phoenix swarm name and strategy-selection semantics are not yet implemented",
        );
    }
    let plan_summary = input.plan_summary.clone().map(|summary| {
        let trimmed = summary.trim().to_string();
        trimmed.chars().take(2_000).collect::<String>()
    });
    let objective = match (input.goal.as_deref(), input.objective.as_deref()) {
        (Some(goal), Some(objective)) if goal.trim() != objective.trim() => {
            return api_error(StatusCode::BAD_REQUEST, "goal and objective must match");
        }
        (Some(goal), _) | (_, Some(goal)) => goal.trim(),
        (None, None) => return api_error(StatusCode::BAD_REQUEST, "goal is required"),
    };
    if objective.len() < 3 || objective.len() > 16 * 1024 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "goal must contain 3..16384 bytes for Phoenix task persistence",
        );
    }
    let mode = input
        .mode
        .as_deref()
        .unwrap_or("auto")
        .trim()
        .to_ascii_lowercase();
    let mode = if mode.is_empty() {
        "auto".to_owned()
    } else {
        mode
    };
    let strategy = match mode.as_str() {
        "auto" | "map_reduce" | "scatter_gather" | "hierarchical" | "debate" | "ensemble"
        | "coding_worktree" => SwarmStrategy::GoalDag,
        "parallel" => SwarmStrategy::ConcurrentWorkflow,
        "read_fanout" | "critical_path_split" => {
            return api_error(
                StatusCode::NOT_IMPLEMENTED,
                "this Alpha swarm topology has no equivalent Phoenix task-worker implementation yet",
            );
        }
        _ => return api_error(StatusCode::BAD_REQUEST, "unknown swarm mode"),
    };
    let (budget, replan_limits) = match input.budget.clone() {
        Some(value) => match alpha_swarm_budget(value) {
            Ok((budget, limits)) => (Some(budget), limits),
            Err(error) => return api_error(StatusCode::BAD_REQUEST, &error),
        },
        None => (None, AlphaReplanLimits::default()),
    };
    let items_were_supplied = input.items.is_some();
    let mut items = input.items.unwrap_or_default();
    if items.len() > 64 {
        return api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Phoenix task plans support at most 64 work items",
        );
    }
    for item in &mut items {
        *item = item.trim().to_owned();
        if item.is_empty() || item.len() > 512 {
            return api_error(
                StatusCode::BAD_REQUEST,
                "each work item must contain 1..512 bytes",
            );
        }
    }
    let map_reduce = mode == "map_reduce";
    let scatter_gather = mode == "scatter_gather";
    let hierarchical = mode == "hierarchical";
    if (mode == "parallel" || map_reduce || scatter_gather) && items.len() < 2 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "parallel, map_reduce and scatter_gather modes require at least two explicit items",
        );
    }
    let max_concurrency = input.max_concurrency.unwrap_or(8);
    if max_concurrency > 16 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "Phoenix swarm concurrency is limited to 16",
        );
    }
    let owner = crate::memory_owner_for_principal(&principal);
    let idempotency_key = input
        .idempotency_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_owned);
    if let Some(key) = &idempotency_key {
        if key.len() > 256 {
            return api_error(
                StatusCode::BAD_REQUEST,
                "idempotency_key is too long (at most 256 bytes)",
            );
        }
    }
    let admission_fingerprint = {
        use sha2::{Digest, Sha256};
        let canonical = json!({
            "goal": objective,
            "mode": mode,
            "items": items,
            "max_concurrency": max_concurrency,
            "budget": budget,
            "auto_replan": input.auto_replan,
            "requires_consensus": input.requires_consensus,
        });
        hex::encode(Sha256::digest(
            serde_json::to_vec(&canonical).unwrap_or_default(),
        ))
    };
    if let Some(key) = &idempotency_key {
        let ledger = state.capability_ledger.clone();
        if let Some(ledger) = ledger {
            let ledger = ledger.scoped_to(&owner);
            let record_id = format!("adm_{}", {
                use sha2::{Digest, Sha256};
                hex::encode(Sha256::digest(key.as_bytes()))[..32].to_string()
            });
            match ledger.get("swarm_admission", &record_id).await {
                Ok(Some(record)) => {
                    let stored_fingerprint = record
                        .body
                        .get("fingerprint")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if stored_fingerprint != admission_fingerprint {
                        return api_error(
                            StatusCode::CONFLICT,
                            "idempotency_key was already used with a different swarm request",
                        );
                    }
                    let Some(swarm_id) = record.body.get("swarm_id").and_then(Value::as_str) else {
                        return api_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "the admission record is missing its swarm binding; create without the key to recover",
                        );
                    };
                    let swarms = state.swarms().scoped_to(&owner);
                    return match swarms.get_swarm(swarm_id).await {
                        Ok(Some(swarm)) => {
                            let mut response = swarm_json(&swarm);
                            response["goal"] = json!(objective);
                            response["mode"] = json!(mode);
                            response["status"] = json!(swarm.state);
                            response["replayed"] = json!(true);
                            response["idempotency_key"] = json!(key);
                            (StatusCode::OK, Json(response)).into_response()
                        }
                        Ok(None) => api_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!("the admission record binds swarm `{swarm_id}`, which no longer exists; create without the key to recover"),
                        ),
                        Err(error) => phoenix_error(error),
                    };
                }
                Ok(None) => {}
                Err(error) => return phoenix_error(error),
            }
        }
    }
    let bots = state.bots().scoped_to(&owner);
    let supplied_members: Vec<(String, Option<String>)> = if input.members.is_empty() {
        Vec::new()
    } else {
        if input.members.len() > 16 {
            return api_error(StatusCode::BAD_REQUEST, "a swarm binds at most 16 members");
        }
        let roster = match bots.list_bots(None, None, 200).await {
            Ok(roster) => roster
                .into_iter()
                .map(|bot| (bot.id.clone(), bot))
                .collect::<std::collections::BTreeMap<_, _>>(),
            Err(error) => return phoenix_error(error),
        };
        let mut bound = Vec::with_capacity(input.members.len());
        let mut seen = std::collections::BTreeSet::new();
        for member in &input.members {
            let bot_id = member.bot_id.trim().to_string();
            if bot_id.is_empty() || bot_id.len() > 128 {
                return api_error(StatusCode::BAD_REQUEST, "member bot_id must be 1-128 bytes");
            }
            if !seen.insert(bot_id.clone()) {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    format!("member bot `{bot_id}` was supplied more than once"),
                );
            }
            let Some(_bot) = roster.get(&bot_id) else {
                return api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("member bot `{bot_id}` is not in this account's roster"),
                );
            };
            bound.push((
                bot_id,
                member.role.clone().filter(|role| !role.trim().is_empty()),
            ));
        }
        bound
    };
    let dispatchable = match bots.list_bots(Some("active"), None, 64).await {
        Ok(bots) => bots.into_iter().find(|bot| {
            BotState::parse(&bot.state).is_some_and(|state| state.is_dispatchable())
                && bot.paused_reason.is_none()
        }),
        Err(error) => return phoenix_error(error),
    };
    let Some(bot) = dispatchable else {
        return api_error(
            StatusCode::CONFLICT,
            "create or activate a dispatchable bot before creating a swarm",
        );
    };

    let mut task_specs = if items.is_empty() {
        match mode.as_str() {
            "debate" => vec![
                ("task-pro".to_owned(), format!("Argue in favor and detail high-value upsides/strengths for: {objective}"), Vec::<String>::new()),
                ("task-con".to_owned(), format!("Analyze adversarial counterarguments, risks, and failure modes for: {objective}"), Vec::new()),
                ("task-evidence".to_owned(), format!("Gather empirical evidence, benchmark figures, and citations for: {objective}"), Vec::new()),
                ("task-judge".to_owned(), format!("Synthesize competing arguments, resolve contradictions, and deliver balanced verdict on: {objective}"), vec!["task-pro".to_owned(), "task-con".to_owned(), "task-evidence".to_owned()]),
            ],
            "ensemble" => vec![
                ("task-sol-1".to_owned(), format!("Formulate approach 1 (Simplicity & Reliability focus) for: {objective}"), Vec::new()),
                ("task-sol-2".to_owned(), format!("Formulate approach 2 (Performance & High Scalability focus) for: {objective}"), Vec::new()),
                ("task-sol-3".to_owned(), format!("Formulate approach 3 (Zero-Dependency & Security focus) for: {objective}"), Vec::new()),
                ("task-evaluator".to_owned(), format!("Score and combine candidate approaches into an optimal synthesized strategy for: {objective}"), vec!["task-sol-1".to_owned(), "task-sol-2".to_owned(), "task-sol-3".to_owned()]),
            ],
            "coding_worktree" => vec![
                ("task-spec".to_owned(), format!("Define component interface contracts and architectural boundaries for: {objective}"), Vec::new()),
                ("task-backend".to_owned(), format!("Implement backend logic, routers and schemas in isolated worktree (.worktrees/backend-impl) for: {objective}"), vec!["task-spec".to_owned()]),
                ("task-frontend".to_owned(), format!("Implement frontend components, state and UI in isolated worktree (.worktrees/frontend-impl) for: {objective}"), vec!["task-spec".to_owned()]),
                ("task-test".to_owned(), format!("Author unit and integration test fixtures in isolated worktree (.worktrees/testing-suite) for: {objective}"), vec!["task-backend".to_owned(), "task-frontend".to_owned()]),
                ("task-integrate".to_owned(), format!("Synthesize unified patch, resolve git conflicts, and verify clean test pass for: {objective}"), vec!["task-test".to_owned()]),
            ],
            _ => vec![("goal".to_owned(), "Execute coordinator swarm goal".to_owned(), Vec::new())],
        }
    } else if hierarchical {
        let mut specs = vec![(
            "leader".to_owned(),
            "Sequence and coordinate the swarm work".to_owned(),
            Vec::<String>::new(),
        )];
        let mut item_keys = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let key = format!("item-{}", index + 1);
            item_keys.push(key.clone());
            specs.push((key, item.clone(), vec!["leader".to_owned()]));
        }
        specs.push((
            "integration".into(),
            "Integrate sequenced work item results".into(),
            item_keys,
        ));
        specs
    } else {
        items
            .iter()
            .enumerate()
            .map(|(index, item)| (format!("item-{}", index + 1), item.clone(), Vec::new()))
            .collect::<Vec<_>>()
    };
    let reduce_node = map_reduce || scatter_gather;
    if reduce_node {
        let dependencies = task_specs.iter().map(|(key, _, _)| key.clone()).collect();
        let title = if map_reduce {
            "Synthesize work item results"
        } else {
            "Gather work item results"
        };
        task_specs.push(("synthesis".into(), title.to_owned(), dependencies));
    }
    if budget
        .as_ref()
        .and_then(|budget| budget.max_tasks)
        .is_some_and(|limit| limit < task_specs.len() as u32)
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "budget.max_tasks is lower than the generated executable task count",
        );
    }
    let effective_concurrency = if max_concurrency == 0 {
        task_specs.len().clamp(1, 16) as u32
    } else {
        max_concurrency.min(task_specs.len().max(1) as u32)
    };
    let estimate_items = if items_were_supplied {
        task_specs
            .iter()
            .filter(|(key, _, _)| key.starts_with("item-"))
            .map(|(_, title, _)| title.clone())
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let estimate = phoenix_orchestrator::swarm_benefit::estimate_swarm_benefit(
        objective,
        items_were_supplied.then_some(estimate_items.as_slice()),
    );
    if budget
        .as_ref()
        .and_then(|budget| budget.run.max_wall_clock_secs)
        .is_some_and(|limit| estimate.estimated_parallel_seconds > limit as f64)
    {
        return api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the static pre-plan wall-time estimate exceeds the supplied wall-clock budget",
        );
    }
    let goal_id = GoalId::new();
    let now = chrono::Utc::now().to_rfc3339();
    let goal = GoalRow {
        id: goal_id.to_string(),
        title: "Coordinator swarm goal".into(),
        description: Some(objective.to_owned()),
        state: GoalState::Planning.as_str().into(),
        plan: None,
        created_at: now.clone(),
        updated_at: None,
        completed_at: None,
        budget: budget
            .as_ref()
            .and_then(|value| serde_json::to_string(value).ok()),
        result: None,
    };
    let tasks = state
        .tasks()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&owner);
    if let Err(error) = tasks.insert_goal(&goal).await {
        return phoenix_error(error);
    }
    let mut ids = HashMap::new();
    let mut task_rows = Vec::with_capacity(task_specs.len());
    for (key, title, _) in &task_specs {
        let id = TaskId::new();
        ids.insert(key.clone(), id);
        task_rows.push(TaskRow {
            id: id.to_string(),
            goal_id: goal_id.to_string(),
            parent_id: None,
            title: title.clone(),
            description: if key == "goal" {
                Some(objective.to_owned())
            } else {
                None
            },
            role: Some("general".into()),
            state: phoenix_core::TaskState::Pending.as_str().into(),
            priority: 0,
            acceptance: None,
            result: None,
            error: None,
            attempts: 0,
            max_attempts: 2,
            model: None,
            created_at: now.clone(),
            updated_at: None,
            started_at: None,
            ended_at: None,
            tokens_in: 0,
            tokens_out: 0,
            cost_micros: 0,
            owner_agent: None,
            ..Default::default()
        });
    }
    let dependencies = task_specs
        .iter()
        .map(|(key, _, parents)| {
            let task_id = ids[key];
            let parents = parents.iter().map(|parent| ids[parent]).collect();
            (task_id, parents)
        })
        .collect::<Vec<_>>();
    let topology_route = if mode == "auto" && !task_specs.is_empty() {
        let deps = task_specs
            .iter()
            .map(|(key, _, parents)| (key.clone(), parents.clone()))
            .collect::<std::collections::BTreeMap<_, _>>();
        Some(phoenix_orchestrator::topology::route_topology(
            phoenix_orchestrator::topology::compute_dag_features(&deps),
            items_were_supplied.then_some(items.as_slice()),
        ))
    } else {
        None
    };
    let persisted_plan = json!({
        "version": 1,
        "revision": 1,
        "summary": objective,
        "tasks": task_specs.iter().map(|(key, title, depends_on)| json!({
            "key": key,
            "title": title,
            "depends_on": depends_on,
        })).collect::<Vec<_>>(),
        "source": "alpha_compatible_swarm_request",
        "mode": mode,
        "auto_replan": input.auto_replan,
        "requires_consensus": input.requires_consensus,
        "consensus": Value::Null,
        "idempotency_key": idempotency_key,
        "admission_fingerprint": admission_fingerprint,
        "worktrees": if mode == "coding_worktree" {
            json!({
                "task-backend": ".worktrees/backend-impl",
                "task-frontend": ".worktrees/frontend-impl",
                "task-test": ".worktrees/testing-suite",
            })
        } else {
            Value::Null
        },
        "max_replans": replan_limits.max_replans.unwrap_or(3),
        "max_consecutive_failures": replan_limits.max_consecutive_failures,
        "topology_route": topology_route
            .as_ref()
            .and_then(|route| serde_json::to_value(route).ok()),
    });
    let plan_json = match serde_json::to_string(&persisted_plan) {
        Ok(plan) => plan,
        Err(_) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not encode swarm task plan",
            )
        }
    };
    if let Err(error) = tasks
        .apply_goal_task_plan(goal_id, plan_json, task_rows, dependencies, Vec::new())
        .await
    {
        tracing::error!(goal_id = %goal_id, %error, "Alpha-compatible swarm task-plan persistence failed; planning goal retained for recovery");
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("swarm plan could not be persisted; recover or remove planning goal {goal_id}"),
        );
    }
    let members = if supplied_members.is_empty() {
        vec![(bot.id.clone(), None)]
    } else {
        supplied_members
    };
    let swarm = match state
        .swarms()
        .scoped_to(&owner)
        .create_swarm(phoenix_storage_surrealdb::SwarmSpec {
            goal_id,
            strategy,
            name: Some("Coordinator swarm"),
            max_concurrency: effective_concurrency,
            budget: budget.clone(),
            plan_summary: plan_summary.as_deref(),
            members: &members,
            actor: ACTOR,
        })
        .await
    {
        Ok(swarm) => swarm,
        Err(error) => {
            tracing::error!(goal_id = %goal_id, %error, "Alpha-compatible swarm creation failed after task-plan persistence");
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("swarm registration failed after task graph persistence for goal {goal_id}; preserve and recover that goal before retrying ({})", error.public_message()),
            );
        }
    };
    if let Some(key) = &idempotency_key {
        if let Some(ledger) = state.capability_ledger.clone() {
            let ledger = ledger.scoped_to(&owner);
            let record_id = format!("adm_{}", {
                use sha2::{Digest, Sha256};
                hex::encode(Sha256::digest(key.as_bytes()))[..32].to_string()
            });
            let admission = json!({
                "key": key,
                "fingerprint": admission_fingerprint,
                "swarm_id": swarm.id,
                "goal_id": goal_id.to_string(),
                "created_at": crate::routes::iso_now(),
            });
            if let Err(error) = ledger
                .put_and_append_event(
                    "swarm_admission",
                    &record_id,
                    "bound",
                    admission,
                    Some(0),
                    "swarm_admission_bound",
                    json!({"swarm_id": swarm.id}),
                )
                .await
            {
                tracing::warn!(swarm_id = %swarm.id, %error, "idempotency admission record could not be persisted; the key is not bound yet");
            }
        }
    }
    let task_count = task_specs.len();
    let projected_wall = estimate.estimated_parallel_seconds;
    let projected_serial = estimate.estimated_serial_seconds;
    let wall_budget_seconds = budget
        .as_ref()
        .and_then(|budget| budget.run.max_wall_clock_secs);
    let tool_budget_calls = budget.as_ref().and_then(|budget| budget.run.max_tool_calls);
    let wall_budget_exceeded = wall_budget_seconds.map(|limit| projected_wall > limit as f64);
    let cost_projection = json!({
        "projected_tasks": task_count,
        "projected_wall_seconds": projected_wall,
        "projected_serial_seconds": projected_serial,
        "estimated_speedup": estimate.estimated_speedup,
        "wall_budget_seconds": wall_budget_seconds,
        "wall_budget_exceeded": wall_budget_exceeded,
        "tool_budget_calls": tool_budget_calls,
        "projected_tokens": null,
        "projected_tool_calls": null,
        "max_concurrency": effective_concurrency,
        "estimate_method": "phoenix_static_goal_heuristic",
        "basis": "pre-plan heuristic only; token and tool projections are unmeasured",
    });
    let mut response = swarm_json(&swarm);
    response["goal"] = json!(objective);
    response["objective"] = json!(objective);
    response["mode"] = json!(mode);
    response["status"] = json!(swarm.state);
    response["auto_replan"] = json!(input.auto_replan);
    response["requires_consensus"] = json!(input.requires_consensus);
    response["members"] = json!(members
        .iter()
        .map(|(bot_id, role)| json!({
            "bot_id": bot_id,
            "role": role,
        }))
        .collect::<Vec<_>>());
    response["plan_summary"] = json!(plan_summary);
    response["replayed"] = json!(false);
    if let Some(route) = &topology_route {
        response["topology_route"] = serde_json::to_value(route).unwrap_or(Value::Null);
    }
    response["cost_projection"] = cost_projection;
    response["task_plan_source"] = json!(if items_were_supplied {
        "user_supplied_items"
    } else {
        "single_goal_task"
    });
    (StatusCode::CREATED, Json(response)).into_response()
}

#[derive(Debug, Clone, Copy, Default)]
struct AlphaReplanLimits {
    max_replans: Option<u32>,
    max_consecutive_failures: Option<u32>,
}

fn alpha_swarm_budget(mut value: Value) -> Result<(SwarmBudget, AlphaReplanLimits), String> {
    let Some(object) = value.as_object_mut() else {
        return Err("budget must be an object".into());
    };
    let mut limits = AlphaReplanLimits::default();
    if let Some(raw) = object.remove("max_replans") {
        let parsed = raw
            .as_u64()
            .filter(|limit| *limit <= 50)
            .ok_or_else(|| "max_replans must be an integer between 0 and 50".to_owned())?;
        limits.max_replans = Some(parsed as u32);
    }
    if let Some(raw) = object.remove("max_consecutive_failures") {
        let parsed = raw.as_u64().filter(|limit| *limit <= 200).ok_or_else(|| {
            "max_consecutive_failures must be an integer between 0 and 200".to_owned()
        })?;
        limits.max_consecutive_failures = Some(parsed as u32);
    }
    let allowed = [
        "max_tasks",
        "max_tokens",
        "max_total_tokens",
        "max_input_tokens",
        "max_output_tokens",
        "max_tool_calls",
        "max_wall_seconds",
        "max_wall_clock_secs",
        "max_cost_micros",
        "max_steps",
    ];
    if let Some(unknown) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!(
            "unsupported Phoenix swarm budget field `{unknown}`"
        ));
    }
    if let Some(limit) = object.remove("max_tokens") {
        if object.contains_key("max_total_tokens") {
            return Err("provide only one of `max_tokens` and `max_total_tokens`".to_owned());
        }
        object.insert("max_total_tokens".to_owned(), limit);
    }
    if let Some(limit) = object.remove("max_wall_seconds") {
        if object.contains_key("max_wall_clock_secs") {
            return Err("provide only one of `max_wall_seconds` and `max_wall_clock_secs`".into());
        }
        let seconds = limit
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0 && *value <= u64::MAX as f64)
            .ok_or_else(|| "max_wall_seconds must be a non-negative finite number".to_owned())?;
        object.insert("max_wall_clock_secs".into(), json!(seconds.ceil() as u64));
    }
    match serde_json::from_value(value) {
        Ok(budget) => Ok((budget, limits)),
        Err(_) => Err("budget contains an invalid or unsupported field".into()),
    }
}

async fn plan_of(
    state: &AppState,
    goal_id: GoalId,
) -> Vec<phoenix_orchestrator::projection::PlanTask> {
    let Some(task_repository) = state.task_repository.as_ref() else {
        return Vec::new();
    };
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

async fn lint_findings(
    state: &AppState,
    goal_id: GoalId,
) -> Vec<phoenix_orchestrator::projection::LintFinding> {
    let plan = plan_of(state, goal_id).await;
    let workspace = state.config.security.workspace_roots.first().cloned();
    phoenix_orchestrator::projection::lint_plan(&plan, workspace.as_deref())
}

/// The portable profile an export publishes.
///
/// Import reads this shape back, so a field added here without a matching
/// read - or the reverse - breaks the round trip. `budget` and `metadata`
/// stay the stored JSON text exactly as the row keeps them.
fn bot_template_json(bot: &BotRow) -> Value {
    json!({
        "name": bot.name,
        "display_name": bot.display_name,
        "role": bot.role,
        "department": bot.department,
        "soul": bot.soul,
        "capabilities": bot.capabilities,
        "toolsets": bot.toolsets,
        "skills": bot.skills,
        "budget": bot.budget,
        "max_concurrency": bot.max_concurrency,
        "metadata": bot.metadata,
    })
}

async fn export_bot_template(
    State(state): State<AppState>,
    axum::extract::Path(bot_id): axum::extract::Path<String>,
) -> Response {
    let bot = match state.bots().get_bot(&bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "bot not found"),
        Err(error) => return phoenix_error(error),
    };
    let template = bot_template_json(&bot);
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

/// The creation fields a template carries back into a new bot.
#[derive(Debug, PartialEq)]
struct TemplateBotFields {
    budget: Option<Budget>,
    max_concurrency: u32,
}

/// Reads the budget and concurrency a template declares.
///
/// Export writes the stored budget as JSON text (the row column is a string)
/// and the concurrency as a number. Import used to hardcode `None`/1 while
/// still answering `imported: true`, so an exported bot came back budgetless
/// and single-threaded. Both budget spellings are accepted: the stored text
/// and a plain object from a hand-written template.
fn template_bot_fields(template: &Value) -> Result<TemplateBotFields, String> {
    let budget = match template.get("budget") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let decoded: Value = serde_json::from_str(raw)
                .map_err(|error| format!("template budget is not valid JSON: {error}"))?;
            Some(
                serde_json::from_value::<Budget>(decoded)
                    .map_err(|error| format!("template budget is invalid: {error}"))?,
            )
        }
        Some(value) => Some(
            serde_json::from_value::<Budget>(value.clone())
                .map_err(|error| format!("template budget is invalid: {error}"))?,
        ),
    };
    let max_concurrency = match template.get("max_concurrency") {
        None | Some(Value::Null) => 1,
        Some(value) => value
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| "template max_concurrency must be an integer".to_owned())?,
    };
    Ok(TemplateBotFields {
        budget,
        max_concurrency,
    })
}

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
    let TemplateBotFields {
        budget,
        max_concurrency,
    } = match template_bot_fields(&template) {
        Ok(fields) => fields,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error),
    };
    match state
        .store
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name,
            display_name: text("display_name").as_deref(),
            role: &role,
            soul: text("soul").as_deref(),
            model: text("model").as_deref(),
            department: text("department").as_deref(),
            capabilities: &list("capabilities"),
            toolsets: &list("toolsets"),
            skills: &list("skills"),
            budget,
            max_concurrency,
            metadata: template.get("metadata"),
            actor: ACTOR,
        })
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
        if bot.state == "paused" {
            findings.push(json!({
                "bot": bot.name,
                "finding": "open_blocker",
                "detail": bot.paused_reason.clone().unwrap_or_else(|| "the bot is paused".into()),
                "rule": "a paused bot is waiting for something; the reason says what",
            }));
        }
        let toolsets = bot.toolsets.to_lowercase();
        if toolsets.contains("shell") && sandbox_mode == "trusted_local" {
            findings.push(json!({
                "bot": bot.name,
                "finding": "shell_capable_on_the_real_host",
                "detail": "the bot can run shell commands and the host is not enforcing a sandbox",
                "rule": "a shell-capable bot needs an enforced sandbox, not a trusted local host",
            }));
        }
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

/// The distinct goal ids one `/api/swarms` page projects, in page order: a
/// goal shared by several swarms is read once for the page, not once per row.
fn page_goal_ids(rows: &[phoenix_storage_surrealdb::SwarmRow]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::new();
    for row in rows {
        if seen.insert(row.goal_id.as_str()) {
            ids.push(row.goal_id.clone());
        }
    }
    ids
}

async fn list_swarms(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListSwarmsQuery>,
) -> Response {
    let goal_id = match query.goal_id.as_deref() {
        Some(raw) => match raw.parse::<GoalId>() {
            Ok(goal_id) => Some(goal_id),
            Err(_) => return api_error(StatusCode::BAD_REQUEST, "invalid goal id"),
        },
        None => None,
    };
    match swarm_repository(&state, &principal)
        .list_swarms(
            goal_id,
            query.state.as_deref(),
            resolved_limit(query.limit, 200),
        )
        .await
    {
        Ok(rows) => match alpha_swarm_page(&state, &principal, &rows).await {
            Ok(data) => Json(json!({"data": data})).into_response(),
            Err(error) => phoenix_error(error),
        },
        Err(error) => phoenix_error(error),
    }
}

async fn get_swarm(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let repository = swarm_repository(&state, &principal);
    let bots = state
        .bots()
        .scoped_to(&crate::memory_owner_for_principal(&principal));
    let swarm = match swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let members = match repository.list_swarm_members(&swarm.id).await {
        Ok(members) => members,
        Err(error) => return phoenix_error(error),
    };
    let mut member_json = Vec::new();
    for member in &members {
        let bot = bots.get_bot(&member.bot_id).await.ok().flatten();
        member_json.push(json!({
            "bot_id": member.bot_id,
            "name": bot.as_ref().map(|bot| bot.name.clone()),
            "role": member.role.clone().or_else(|| bot.as_ref().map(|bot| bot.role.clone())),
            "state": bot.as_ref().map(|bot| bot.state.clone()),
            "paused": bot.as_ref().is_some_and(|bot| bot.paused_reason.is_some()),
            "joined_at": member.joined_at,
        }));
    }
    let view = match alpha_swarm_view(&state, &principal, &swarm).await {
        Ok(view) => view,
        Err(error) => return phoenix_error(error),
    };
    let mut body = match view.plan {
        Value::Object(map) => map,
        _ => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "swarm projection is not an object",
            )
        }
    };
    body.insert("data".into(), view.legacy);
    body.insert("members".into(), json!(member_json));
    body.insert("task_summary".into(), view.task_summary);
    Json(Value::Object(body)).into_response()
}

/// What `/api/swarms/{id}/start` must do to the bound goal before asking the
/// repository to start the swarm. The repository only starts a swarm whose
/// goal is active, while `POST /api/swarms` admits both in `planning`; without
/// this step the start route refuses the exact state its sibling create route
/// produces (the run-async route already activates a planning goal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartGoalPlan {
    Activate,
    AlreadyActive,
    Refuse,
}

fn start_goal_plan(state: &str) -> StartGoalPlan {
    match GoalState::parse(state) {
        Some(GoalState::Planning) => StartGoalPlan::Activate,
        Some(GoalState::Active) => StartGoalPlan::AlreadyActive,
        _ => StartGoalPlan::Refuse,
    }
}

async fn start_swarm(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let swarm = match swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let Ok(goal_id) = GoalId::from_str(&swarm.goal_id) else {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the swarm's goal id is invalid",
        );
    };
    let tasks = task_repository(&state, &principal);
    let goal = match tasks.get_goal(goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "swarm goal not found"),
        Err(error) => return phoenix_error(error),
    };
    match start_goal_plan(&goal.state) {
        StartGoalPlan::Activate => {
            if let Err(error) = tasks.update_goal_state(goal_id, GoalState::Active).await {
                return phoenix_error(error);
            }
        }
        StartGoalPlan::AlreadyActive => {}
        StartGoalPlan::Refuse => {
            return api_error(
                StatusCode::CONFLICT,
                format!("swarm goal is `{}` and cannot be started", goal.state),
            )
        }
    }
    match swarm_repository(&state, &principal)
        .start_swarm(&swarm_id, ACTOR)
        .await
    {
        Ok((swarm, assigned)) => Json(json!({
            "data": swarm_json(&swarm),
            "assigned_tasks": assigned,
        }))
        .into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn pause_swarm(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Json(input): Json<OptionalReason>,
) -> Response {
    match swarm_repository(&state, &principal)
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

async fn resume_swarm(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    match swarm_repository(&state, &principal)
        .transition_swarm_state(&swarm_id, SwarmState::Running, ACTOR, None)
        .await
    {
        Ok(swarm) => Json(json!({"data": swarm_json(&swarm)})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn cancel_swarm(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Json(input): Json<OptionalReason>,
) -> Response {
    match swarm_repository(&state, &principal)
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
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Json(input): Json<SwarmMemberInput>,
) -> Response {
    match swarm_repository(&state, &principal)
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
    State(state): State<AppState>,
    principal: Principal,
    Path((swarm_id, bot_id)): Path<(String, String)>,
) -> Response {
    match swarm_repository(&state, &principal)
        .remove_swarm_member(&swarm_id, &bot_id)
        .await
    {
        Ok(()) => Json(json!({"data": true})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn swarm_events(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Query(query): Query<LimitQuery>,
) -> Response {
    let repository = swarm_repository(&state, &principal);
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
        return response;
    }
    let limit = query.resolve(50);
    match repository.swarm_events(&swarm_id, limit).await {
        Ok(mut rows) => {
            rows.sort_by_key(|row| row.seq);
            let events = rows.iter().map(alpha_swarm_event_json).collect::<Vec<_>>();
            Json(Value::Array(events)).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwarmTaskCheckpointRequest {
    summary: String,
    #[serde(default = "empty_artifact_list")]
    artifacts: Vec<Value>,
}

fn empty_artifact_list() -> Vec<Value> {
    Vec::new()
}

async fn record_swarm_task_checkpoint(
    State(state): State<AppState>,
    principal: Principal,
    Path((swarm_id, task_id)): Path<(String, String)>,
    Json(input): Json<SwarmTaskCheckpointRequest>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
        return response;
    }
    let Some(artifact_repository) = state.artifact_repository.as_ref() else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "checkpoint artifact verification requires the SurrealDB repository",
        );
    };
    let scoped_artifacts =
        artifact_repository.scoped_to(&crate::memory_owner_for_principal(&principal));
    for (index, artifact) in input.artifacts.iter().enumerate() {
        let Some(fields) = artifact.as_object() else {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "checkpoint artifacts must be objects with path and digest fields",
            );
        };
        if fields.len() != 2 {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "checkpoint artifact objects must contain exactly path and digest",
            );
        }
        let (Some(path), Some(digest)) = (
            fields.get("path").and_then(Value::as_str),
            fields.get("digest").and_then(Value::as_str),
        ) else {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "checkpoint artifact path and digest must be strings",
            );
        };
        let safe_relative_path = !path.trim().is_empty()
            && path.len() <= 4096
            && !path.contains('\\')
            && !path.contains(':')
            && !path.contains('\0')
            && !path.starts_with('/')
            && !path
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..");
        let valid_digest = digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if !safe_relative_path || !valid_digest {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "checkpoint artifact paths must be normalized relative paths and digests must be lowercase SHA-256 hex",
            );
        }
        match scoped_artifacts
            .contains_artifact_digest(path, digest)
            .await
        {
            Ok(true) => {}
            Ok(false) => {
                return crate::api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("checkpoint artifact {index} has no matching SurrealDB lineage record"),
                );
            }
            Err(error) => return phoenix_error(error),
        }
    }
    let actor = crate::memory_owner_for_principal(&principal);
    match swarm_repository(&state, &principal)
        .record_swarm_task_checkpoint(
            &swarm_id,
            &task_id,
            &actor,
            &input.summary,
            &Value::Array(input.artifacts),
        )
        .await
    {
        Ok(()) => (
            StatusCode::CREATED,
            Json(json!({"data":{"swarm_id":swarm_id,"task_id":task_id,"recorded":true}})),
        )
            .into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReassignSwarmTaskRequest {
    bot_id: String,
    reason: String,
}

async fn reassign_swarm_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((swarm_id, task_id)): Path<(String, String)>,
    Json(input): Json<ReassignSwarmTaskRequest>,
) -> Response {
    reassign_swarm_task_inner(state, principal, swarm_id, task_id, input, false).await
}

async fn salvage_swarm_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((swarm_id, task_id)): Path<(String, String)>,
    Json(input): Json<ReassignSwarmTaskRequest>,
) -> Response {
    reassign_swarm_task_inner(state, principal, swarm_id, task_id, input, true).await
}

async fn reassign_swarm_task_inner(
    state: AppState,
    principal: Principal,
    swarm_id: String,
    task_id: String,
    input: ReassignSwarmTaskRequest,
    salvage_exhausted: bool,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
        return response;
    }
    if TaskId::from_str(&task_id).is_err() {
        return api_error(StatusCode::BAD_REQUEST, "invalid task id");
    }
    let actor = crate::memory_owner_for_principal(&principal);
    match swarm_repository(&state, &principal)
        .reassign_swarm_task(
            &swarm_id,
            &task_id,
            &input.bot_id,
            &actor,
            &input.reason,
            salvage_exhausted,
        )
        .await
    {
        Ok(handoff) => Json(json!({"data": handoff})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

/// Query for the swarm-blackboard read. Deliberately route-local and
/// `deny_unknown_fields`: [`LimitQuery`] accepts unknown keys, so
/// `topic`/`task_id`/`since_sequence` sent by the frontend were silently
/// ignored and the unfiltered window looked filtered. An unsupported filter is
/// now a 400 instead of a quiet full list.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwarmMessageListQuery {
    limit: Option<usize>,
}

async fn swarm_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Query(query): Query<SwarmMessageListQuery>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
        return response;
    }
    let limit = resolved_limit(query.limit, SWARM_MESSAGES_DEFAULT_LIMIT);
    match state
        .agent_messages()
        .list_agent_messages(Some(&swarm_id), None, limit)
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
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Json(input): Json<SwarmMessageRequest>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
        return response;
    }
    let sender = match resolve_bot_id_for_owner(&state, &input.from, &principal).await {
        Ok(sender) => sender,
        Err(response) => return response,
    };
    let recipient = match input.to.as_deref() {
        Some(reference) => match resolve_bot_id_for_owner(&state, reference, &principal).await {
            Ok(recipient) => Some(recipient),
            Err(response) => return response,
        },
        None => None,
    };
    match state
        .agent_messages()
        .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
            swarm_id: Some(&swarm_id),
            topic: input.topic.as_deref(),
            from_bot: &sender,
            to_bot: recipient.as_deref(),
            kind: input.kind.as_deref(),
            content: &input.message,
            payload: input.payload.as_ref(),
            correlation_id: input.correlation_id.as_deref(),
        })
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

async fn swarm_tasks(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let repository = swarm_repository(&state, &principal);
    let swarm = match swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    // Use the same view as /metrics and the swarm list: a planning swarm has
    // no task_swarm relations yet, but its goal may already hold pending tasks.
    // Reading only assigned rows made /tasks disagree with /metrics (QA-123).
    let goal_id = match GoalId::from_str(&swarm.goal_id) {
        Ok(goal_id) => goal_id,
        Err(error) => return phoenix_error(phoenix_core::PhoenixError::Invalid(error.to_string())),
    };
    let tasks = match crate::workforce::swarm_view_tasks(&state, &principal, &swarm, goal_id).await
    {
        Ok(tasks) => tasks,
        Err(error) => return phoenix_error(error),
    };
    let events = match repository.swarm_events(&swarm.id, 500).await {
        Ok(events) => events,
        Err(error) => return phoenix_error(error),
    };
    let checkpoints = latest_swarm_checkpoints(&events);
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
                "result": task.result,
                "error": task.error,
                "assigned_bot": swarm_task.assigned_bot,
                "owner_agent": task.owner_agent,
                "last_checkpoint": checkpoints.get(&task.id),
                "updated_at": task.updated_at,
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data, "checkpoint_history_truncated": events.len() == 500})).into_response()
}

fn latest_swarm_checkpoints(events: &[WorkforceEventRow]) -> HashMap<String, Value> {
    let mut checkpoints = HashMap::new();
    for event in events
        .iter()
        .filter(|event| event.kind == "task.checkpoint")
    {
        let Ok(payload) = serde_json::from_str::<Value>(&event.payload) else {
            continue;
        };
        let Some(task_id) = payload.get("task_id").and_then(Value::as_str) else {
            continue;
        };
        checkpoints.entry(task_id.to_owned()).or_insert_with(|| {
            json!({
                "summary": payload.get("summary"),
                "artifacts": payload.get("artifacts").cloned().unwrap_or_else(|| json!([])),
                "event_id": event.id,
                "seq": event.seq,
                "created_at": event.created_at,
            })
        });
    }
    checkpoints
}

async fn swarm_graph(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let repository = swarm_repository(&state, &principal);
    let swarm = match swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let tasks = match repository.list_swarm_tasks(&swarm.id).await {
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
    let task_repository: std::sync::Arc<dyn phoenix_storage_surrealdb::TaskRepository> = state
        .task_repository
        .as_ref()
        .map(|repository| repository.scoped_to(&crate::memory_owner_for_principal(&principal)))
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()));
    let all_edges = match task_repository
        .list_goal_task_dependency_edges(goal_id)
        .await
    {
        Ok(edges) => edges,
        Err(error) => return phoenix_error(error),
    };
    let edges = all_edges
        .into_iter()
        .filter(|(task_id, depends_on)| owned.contains(task_id) && owned.contains(depends_on))
        .collect::<Vec<_>>();
    let all_routes = match task_repository.list_goal_task_routes(goal_id).await {
        Ok(routes) => routes,
        Err(error) => return phoenix_error(error),
    };
    let routes = all_routes
        .into_iter()
        .filter(|route| owned.contains(&route.source) && owned.contains(&route.target))
        .collect::<Vec<_>>();
    let graph_rows = tasks
        .iter()
        .map(|swarm_task| phoenix_storage_surrealdb::TaskGraphRow {
            id: swarm_task.task.id.clone(),
            title: swarm_task.task.title.clone(),
            role: swarm_task.task.role.clone(),
            state: swarm_task.task.state.clone(),
            assigned_bot: swarm_task.assigned_bot.clone(),
            attempts: swarm_task.task.attempts,
        })
        .collect::<Vec<_>>();
    let checkpoint_events = match repository.swarm_events(&swarm.id, 500).await {
        Ok(events) => events,
        Err(error) => return phoenix_error(error),
    };
    let checkpoints = latest_swarm_checkpoints(&checkpoint_events);
    match phoenix_orchestrator::inspect_goal_plan(&graph_rows, &edges, &routes) {
        Ok(graph) => {
            let mut nodes = serde_json::to_value(graph.nodes).unwrap_or_else(|_| json!([]));
            if let Some(nodes) = nodes.as_array_mut() {
                for node in nodes {
                    let Some(task_id) = node.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    node["last_checkpoint"] =
                        checkpoints.get(task_id).cloned().unwrap_or(Value::Null);
                }
            }
            Json(json!({
                "swarm_id": swarm.id,
                "goal_id": swarm.goal_id,
                "nodes": nodes,
                "edges": graph.edges,
                "workflow": graph.analysis,
                "checkpoint_history_truncated": checkpoint_events.len() == 500,
            }))
            .into_response()
        }
        Err(error) => api_error(StatusCode::UNPROCESSABLE_ENTITY, error.public_message()),
    }
}

#[derive(Deserialize)]
struct ProposeSwarmPlan {
    base_version: i64,
    plan: Value,
    rationale: String,
}

#[derive(Deserialize)]
struct ReviewSwarmPlan {
    decision: String,
    note: Option<String>,
}

async fn get_swarm_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let repository = swarm_repository(&state, &principal);
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
        return response;
    }
    match repository.list_swarm_plan_revisions(&swarm_id, 100).await {
        Ok(revisions) => {
            let current = revisions
                .iter()
                .filter(|revision| revision.state == "approved")
                .max_by_key(|revision| revision.version);
            Json(json!({
                "current": current.map(|revision| json!({"version":revision.version,"plan":serde_json::from_str::<Value>(&revision.plan_json).unwrap_or(Value::Null),"rationale":revision.rationale,"approved_at":revision.reviewed_at})),
                    "revisions": revisions.iter().map(|revision| json!({"id":revision.id,"version":revision.version,"base_version":revision.base_version,"state":revision.state,"plan":serde_json::from_str::<Value>(&revision.plan_json).unwrap_or(Value::Null),"rationale":revision.rationale,"proposer":revision.proposer,"reviewer":revision.reviewer,"review_note":revision.review_note,"created_at":revision.created_at,"reviewed_at":revision.reviewed_at})).collect::<Vec<_>>(),
            })).into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

async fn propose_swarm_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Json(body): Json<ProposeSwarmPlan>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
        return response;
    }
    let encoded = match serde_json::to_string(&body.plan) {
        Ok(value) => value,
        Err(error) => return api_error(StatusCode::BAD_REQUEST, error.to_string()),
    };
    if !body.plan.is_object() || encoded.len() > 128 * 1024 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "plan must be a JSON object no larger than 128 KiB",
        );
    }
    match swarm_repository(&state, &principal)
        .propose_swarm_plan(
            &swarm_id,
            body.base_version,
            &encoded,
            &body.rationale,
            ACTOR,
        )
        .await
    {
        Ok(revision) => (StatusCode::CREATED, Json(json!({"data":revision}))).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn review_swarm_plan(
    State(state): State<AppState>,
    principal: Principal,
    Path((swarm_id, revision_id)): Path<(String, String)>,
    Json(body): Json<ReviewSwarmPlan>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
        return response;
    }
    let approve = match body.decision.trim().to_ascii_lowercase().as_str() {
        "approve" | "approved" | "accept" => true,
        "reject" | "rejected" | "deny" => false,
        _ => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "decision must be approve or reject",
            );
        }
    };
    let mut executable_plan = None;
    if approve {
        let revisions = match swarm_repository(&state, &principal)
            .list_swarm_plan_revisions(&swarm_id, 500)
            .await
        {
            Ok(revisions) => revisions,
            Err(error) => return phoenix_error(error),
        };
        let Some(revision) = revisions.iter().find(|revision| revision.id == revision_id) else {
            return api_error(StatusCode::NOT_FOUND, "swarm plan revision not found");
        };
        let input = match serde_json::from_str::<
            phoenix_orchestrator::hierarchical_plan::HierarchicalPlan,
        >(&revision.plan_json)
        {
            Ok(input) => input,
            Err(_) => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "plan must use the hierarchical task-plan format",
                );
            }
        };
        let compiled =
            match phoenix_orchestrator::hierarchical_plan::compile_hierarchical_plan(&input) {
                Ok(compiled) => compiled,
                Err(error) => return api_error(StatusCode::BAD_REQUEST, error.public_message()),
            };
        let mut metadata =
            match phoenix_orchestrator::hierarchical_plan::hierarchy_metadata(&input, &compiled) {
                Ok(metadata) => metadata,
                Err(error) => return api_error(StatusCode::BAD_REQUEST, error.public_message()),
            };
        let goal_id = match GoalId::from_str(&match swarm_repository(&state, &principal)
            .get_swarm(&swarm_id)
            .await
        {
            Ok(Some(swarm)) => swarm.goal_id,
            Ok(None) => return api_error(StatusCode::NOT_FOUND, "swarm not found"),
            Err(error) => return phoenix_error(error),
        }) {
            Ok(id) => id,
            Err(_) => return api_error(StatusCode::BAD_REQUEST, "swarm has an invalid goal id"),
        };
        let owner_id = crate::memory_owner_for_principal(&principal);
        let task_repository = state
            .task_repository
            .as_ref()
            .map(|repository| repository.scoped_to(&owner_id));
        let goal = match if let Some(repository) = &task_repository {
            repository.get_goal(goal_id).await
        } else {
            state.store.get_goal(goal_id).await
        } {
            Ok(Some(goal)) => goal,
            Ok(None) => return api_error(StatusCode::NOT_FOUND, "goal not found"),
            Err(error) => return phoenix_error(error),
        };
        let existing_tasks = match if let Some(repository) = &task_repository {
            repository.list_tasks_by_goal(goal_id).await
        } else {
            state.store.list_tasks_by_goal(goal_id).await
        } {
            Ok(tasks) => tasks,
            Err(error) => return phoenix_error(error),
        };
        let mut previous_task_ids = HashMap::<String, TaskId>::new();
        if !existing_tasks.is_empty() {
            let persisted_plan = goal
                .plan
                .as_deref()
                .and_then(|plan| serde_json::from_str::<Value>(plan).ok());
            let Some(task_ids) = persisted_plan
                .as_ref()
                .and_then(|plan| plan.get("task_ids"))
                .and_then(Value::as_object)
            else {
                return api_error(
                    StatusCode::CONFLICT,
                    "existing tasks lack stable plan identity metadata and cannot be reconciled safely",
                );
            };
            for (key, value) in task_ids {
                let Some(raw_id) = value.as_str() else {
                    return api_error(
                        StatusCode::CONFLICT,
                        "persisted plan task identities are invalid",
                    );
                };
                let id = match TaskId::from_str(raw_id) {
                    Ok(id) => id,
                    Err(_) => {
                        return api_error(
                            StatusCode::CONFLICT,
                            "persisted plan task identities are invalid",
                        );
                    }
                };
                if previous_task_ids.insert(key.clone(), id).is_some() {
                    return api_error(
                        StatusCode::CONFLICT,
                        "persisted plan task identities are duplicated",
                    );
                }
            }
            let mapped_ids = previous_task_ids
                .values()
                .map(ToString::to_string)
                .collect::<std::collections::HashSet<_>>();
            let stored_ids = existing_tasks
                .iter()
                .map(|task| task.id.clone())
                .collect::<std::collections::HashSet<_>>();
            if mapped_ids.len() != previous_task_ids.len() || mapped_ids != stored_ids {
                return api_error(
                    StatusCode::CONFLICT,
                    "persisted plan identities no longer match the goal task set",
                );
            }
        }
        let tasks = compiled
            .tasks
            .iter()
            .map(|task| {
                let id = previous_task_ids
                    .get(&task.key)
                    .copied()
                    .unwrap_or_else(TaskId::new);
                (
                    task.key.clone(),
                    TaskRow {
                        id: id.to_string(),
                        goal_id: goal_id.to_string(),
                        parent_id: None,
                        title: task.title.clone(),
                        description: task.description.clone(),
                        role: task.role.clone(),
                        state: phoenix_core::TaskState::Pending.as_str().to_owned(),
                        priority: task.priority,
                        acceptance: task.acceptance.clone(),
                        result: None,
                        error: None,
                        attempts: 0,
                        max_attempts: 2,
                        model: None,
                        created_at: chrono::Utc::now().to_rfc3339(),
                        updated_at: None,
                        started_at: None,
                        ended_at: None,
                        tokens_in: 0,
                        tokens_out: 0,
                        cost_micros: 0,
                        owner_agent: None,
                        ..Default::default()
                    },
                )
            })
            .collect::<Vec<_>>();
        let key_ids = tasks
            .iter()
            .map(|(key, row)| {
                (
                    key.clone(),
                    TaskId::from_str(&row.id).expect("new task id is valid"),
                )
            })
            .collect::<std::collections::HashMap<_, _>>();
        let task_id_map = tasks
            .iter()
            .map(|(key, row)| (key.clone(), row.id.clone()))
            .collect::<std::collections::BTreeMap<_, _>>();
        if let Some(links) = metadata
            .get_mut("task_links")
            .and_then(Value::as_object_mut)
        {
            for (key, link) in links {
                if let Some(link) = link.as_object_mut() {
                    if let Some(id) = task_id_map.get(key) {
                        link.insert("task_id".into(), Value::String(id.clone()));
                    }
                }
            }
        }
        let plan_json = match serde_json::to_string(&json!({
            "version": 1,
            "summary": compiled.summary.clone(),
            "tasks": input,
            "task_ids": task_id_map,
            "hierarchy": metadata,
        })) {
            Ok(plan) if plan.len() <= 60 * 1024 => plan,
            Ok(_) => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "compiled task plan exceeds the storage limit",
                );
            }
            Err(_) => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "compiled task plan could not be serialized",
                );
            }
        };
        let task_rows = tasks.iter().map(|(_, row)| row.clone()).collect::<Vec<_>>();
        let dependencies = compiled
            .tasks
            .iter()
            .map(|task| {
                let id = key_ids[&task.key];
                let parents = task
                    .depends_on
                    .iter()
                    .map(|key| key_ids[key])
                    .collect::<Vec<_>>();
                (id, parents)
            })
            .collect::<Vec<_>>();
        executable_plan = Some((goal_id, plan_json, task_rows, dependencies));
    }
    let repository = swarm_repository(&state, &principal);
    if approve {
        let Some((_goal_id, plan_json, tasks, dependencies)) = executable_plan else {
            return api_error(
                StatusCode::BAD_REQUEST,
                "approved plan could not be compiled",
            );
        };
        return match repository
            .approve_swarm_plan_with_tasks(
                &swarm_id,
                &revision_id,
                ACTOR,
                body.note.as_deref(),
                plan_json,
                tasks,
                dependencies,
            )
            .await
        {
            Ok(revision) => Json(json!({"data":revision})).into_response(),
            Err(error) => phoenix_error(error),
        };
    }
    match repository
        .review_swarm_plan(
            &swarm_id,
            &revision_id,
            approve,
            ACTOR,
            body.note.as_deref(),
        )
        .await
    {
        Ok(revision) => Json(json!({"data":revision})).into_response(),
        Err(error) => phoenix_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot_profile(id: &str, declared: Option<&str>) -> phoenix_bot::BotProfile {
        phoenix_bot::BotProfile {
            id: id.to_string(),
            name: format!("name-{id}"),
            metadata: declared.map(|scope| json!({"memory_scope": scope})),
            ..phoenix_bot::BotProfile::default()
        }
    }

    #[test]
    fn a_bot_without_a_declared_scope_is_reported_as_the_private_default() {
        let (scope, key, source) = resolved_bot_memory_scope(&bot_profile("bot-1", None));
        assert_eq!(scope, phoenix_bot::BotMemoryScope::Bot);
        assert_eq!(key, "bot:bot-1");
        assert_eq!(
            source, "default",
            "a derived scope must say it was derived, not declared"
        );
    }

    #[test]
    fn every_declared_scope_variant_is_reported_as_declared() {
        for (declared, expected_key) in [
            ("bot", "bot:bot-1"),
            ("project:alpha", "project:alpha"),
            ("shared:research", "shared:research"),
            ("workspace", "workspace"),
        ] {
            let (_, key, source) = resolved_bot_memory_scope(&bot_profile("bot-1", Some(declared)));
            assert_eq!(key, expected_key, "declared {declared}");
            assert_eq!(source, "declared", "declared {declared}");
        }
    }

    #[test]
    fn an_unrecognized_declaration_is_reported_as_the_default() {
        let (scope, key, source) = resolved_bot_memory_scope(&bot_profile("bot-1", Some("typo")));
        assert_eq!(scope, phoenix_bot::BotMemoryScope::Bot);
        assert_eq!(key, "bot:bot-1");
        assert_eq!(
            source, "default",
            "an unparsable declaration is not a declaration"
        );
    }

    #[test]
    fn clearing_requires_the_bot_to_be_named() {
        assert!(confirm_names_bot("bot-1", "bot-1", "Alpha"));
        assert!(confirm_names_bot("  alpha  ", "bot-1", "Alpha"));
        assert!(!confirm_names_bot("", "bot-1", "Alpha"));
        assert!(!confirm_names_bot("   ", "bot-1", "Alpha"));
        assert!(
            !confirm_names_bot("beta", "bot-1", "Alpha"),
            "another bot's name must never confirm this clear"
        );
    }

    fn inbox_message(content: &str) -> AgentMessageRow {
        AgentMessageRow {
            id: "msg-1".to_owned(),
            swarm_id: None,
            topic: None,
            from_bot: "alpha".to_owned(),
            to_bot: Some("bot-1".to_owned()),
            kind: "note".to_owned(),
            content: content.to_owned(),
            payload: "{}".to_owned(),
            correlation_id: None,
            group_id: None,
            reply_to: None,
            pinned: false,
            status: "unread".to_owned(),
            read_at: None,
            acked_at: None,
            created_at: "2026-12-17T00:00:00Z".to_owned(),
        }
    }

    /// The editor renders these profile fields locked because `BotPatch` does
    /// not accept them (pinned by `frontend/tests/unit/bot-detail-panel.test.mjs`).
    /// The refusal must name the field, so "unknown field" is not a blank 422.
    #[test]
    fn the_patch_contract_refuses_profile_only_fields_with_a_reason() {
        for field in [
            "avatar",
            "reports_to",
            "succession_fallback",
            "responsibilities",
            "routines",
            "status",
            "reputation_score",
            "task_stats",
            "heartbeat",
            "last_active",
        ] {
            let error = serde_json::from_value::<BotPatch>(json!({field: "x"}))
                .expect_err("a field the editor locks must be refused by the PATCH contract");
            let message = error.to_string();
            assert!(
                message.contains(field),
                "the refusal names `{field}`: {message}"
            );
        }
    }

    #[test]
    fn the_roster_row_omits_activity_unless_it_was_requested() {
        let mut row = json!({"name": "alpha"});
        apply_activity_fields(&mut row, None);
        assert_eq!(row, json!({"name": "alpha"}));
    }

    #[test]
    fn the_activity_projection_publishes_every_measured_field() {
        let activity = BotActivity {
            unread_count: 3,
            last_message_preview: Some("ship it".to_owned()),
            last_message_at: Some(1_750_000_000),
            last_message_sender: Some("alpha".to_owned()),
            last_message_withheld: false,
            task_stats: json!({
                "total_runs": 2.0,
                "completed": 1.0,
                "failed": null,
                "avg_duration_sec": null,
            }),
            reputation_score: None,
        };
        let mut row = json!({"name": "beta"});
        apply_activity_fields(&mut row, Some(&activity));
        assert_eq!(row["unread_count"], json!(3));
        assert_eq!(row["last_message_preview"], json!("ship it"));
        assert_eq!(row["last_message_at"], json!(1_750_000_000));
        assert_eq!(row["last_message_sender"], json!("alpha"));
        assert_eq!(row["last_message_withheld"], json!(false));
        assert_eq!(row["task_stats"]["total_runs"], json!(2.0));
        // An unmeasured reputation is null, never a fabricated score.
        assert_eq!(row["reputation_score"], Value::Null);
    }

    #[test]
    fn a_plain_message_is_previewed_with_a_bounded_body_and_epoch_seconds() {
        let long = "x".repeat(ACTIVITY_PREVIEW_CHARS + 20);
        let message = inbox_message(&long);
        let redacted = long.clone();
        let (preview, at, sender, withheld) = last_message_activity(&message, redacted);
        assert_eq!(
            preview.map(|text| text.chars().count()),
            Some(ACTIVITY_PREVIEW_CHARS)
        );
        assert!(!withheld);
        assert_eq!(at, Some(1_797_465_600));
        assert_eq!(sender.as_deref(), Some("alpha"));
    }

    #[test]
    fn a_secret_bearing_message_body_is_withheld_not_previewed() {
        let message = inbox_message("the key is sk-abcdefghijklmnop");
        let redacted = "the key is [REDACTED]".to_owned();
        let (preview, at, sender, withheld) = last_message_activity(&message, redacted);
        assert_eq!(
            preview, None,
            "the body must not leak what redaction removed"
        );
        assert!(withheld, "the flag explains the null preview");
        assert_eq!(at, Some(1_797_465_600), "the message still happened");
        assert_eq!(sender.as_deref(), Some("alpha"));
    }

    #[test]
    fn starting_a_swarm_activates_only_a_planning_goal() {
        // A freshly admitted swarm's goal is planning: start must activate it,
        // exactly like the run-async route does.
        assert_eq!(start_goal_plan("planning"), StartGoalPlan::Activate);
        assert_eq!(start_goal_plan("active"), StartGoalPlan::AlreadyActive);
        // A paused, cancelled or finished goal is a refusal with a reason, not
        // a silent activation.
        assert_eq!(start_goal_plan("paused"), StartGoalPlan::Refuse);
        assert_eq!(start_goal_plan("cancelled"), StartGoalPlan::Refuse);
        assert_eq!(start_goal_plan("completed"), StartGoalPlan::Refuse);
        assert_eq!(start_goal_plan("not-a-state"), StartGoalPlan::Refuse);
    }

    #[test]
    fn bot_template_secret_scan_blocks_and_redacts_credentials() {
        let template = json!({
            "name": "leaky",
            "soul": "the key is sk-abcdefghijklmnop"
        });
        let report = phoenix_security::ScanReport::new(phoenix_security::scan_json(&template));

        assert!(!report.clean);
        let rendered = serde_json::to_string(&report.to_json()).unwrap();
        assert!(!rendered.contains("abcdefghijklmnop"));
    }

    fn swarm_test_task(
        id: &str,
        state: &str,
        started_at: Option<&str>,
        ended_at: Option<&str>,
    ) -> SwarmTaskRow {
        SwarmTaskRow {
            task: TaskRow {
                id: id.to_owned(),
                goal_id: "goal".to_owned(),
                parent_id: None,
                title: format!("task {id}"),
                description: None,
                role: None,
                state: state.to_owned(),
                priority: 0,
                acceptance: None,
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 1,
                model: None,
                created_at: "2026-10-29T00:00:00Z".to_owned(),
                updated_at: None,
                started_at: started_at.map(str::to_owned),
                ended_at: ended_at.map(str::to_owned),
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
                ..TaskRow::default()
            },
            assigned_bot: None,
        }
    }

    #[test]
    fn swarm_telemetry_measures_serial_collapse_from_recorded_intervals() {
        let sequential = vec![
            swarm_test_task(
                "a",
                "completed",
                Some("2026-10-29T00:00:00Z"),
                Some("2026-10-29T00:01:00Z"),
            ),
            swarm_test_task(
                "b",
                "completed",
                Some("2026-10-29T00:01:00Z"),
                Some("2026-10-29T00:02:00Z"),
            ),
        ];
        let telemetry = alpha_swarm_telemetry(&sequential);
        assert_eq!(
            telemetry["parallelism_realised"]["max_concurrent_observed"],
            1
        );
        assert_eq!(telemetry["parallelism_realised"]["state"], "collapsed");
        assert_eq!(telemetry["risk_signals"][0], "serial_collapse");

        let overlapping = vec![
            swarm_test_task(
                "a",
                "completed",
                Some("2026-10-29T00:00:00Z"),
                Some("2026-10-29T00:02:00Z"),
            ),
            swarm_test_task(
                "b",
                "completed",
                Some("2026-10-29T00:01:00Z"),
                Some("2026-10-29T00:03:00Z"),
            ),
        ];
        let telemetry = alpha_swarm_telemetry(&overlapping);
        assert_eq!(
            telemetry["parallelism_realised"]["max_concurrent_observed"],
            2
        );
        assert_eq!(telemetry["parallelism_realised"]["state"], "parallel");
    }

    #[test]
    fn swarm_telemetry_flags_a_wide_fan_out_that_produced_little() {
        let mut tasks = Vec::new();
        for index in 0..4 {
            let state = if index == 0 { "completed" } else { "failed" };
            let mut task = swarm_test_task(&format!("t{index}"), state, None, None);
            if index == 0 {
                task.task.result = Some("kept".to_owned());
            }
            tasks.push(task);
        }
        let telemetry = alpha_swarm_telemetry(&tasks);
        assert_eq!(telemetry["subtask_completion_ratio"]["tasks_spawned"], 4);
        assert_eq!(
            telemetry["subtask_completion_ratio"]["completion_ratio"],
            0.25
        );
        assert_eq!(telemetry["subtask_completion_ratio"]["state"], "spurious");
        assert_eq!(telemetry["parallelism_realised"]["state"], "unknown");
        assert_eq!(telemetry["risk_signals"][0], "spurious_parallelism");
    }

    #[test]
    fn a_swarm_task_reports_no_worker_type_until_a_bot_claims_it() {
        let mut task = swarm_test_task("a", "pending", None, None);
        task.task.acceptance = Some("cargo test --workspace".to_owned());
        let row = alpha_swarm_task_json(&task.task, None, &["root".to_owned()]);
        assert!(row.get("worker_type").is_none());
        assert_eq!(row["assigned_worker"], Value::Null);
        assert_eq!(row["dependencies"][0], "root");
        assert_eq!(row["acceptance_status"], "unverified");
        assert_eq!(
            row["acceptance_criteria"][0]["text"],
            "cargo test --workspace"
        );
        assert_eq!(row["token_usage"]["total_tokens"], 0);
        assert!(row.get("tool_calls").is_none());

        let claimed = alpha_swarm_task_json(&task.task, Some("bot-1"), &[]);
        assert_eq!(claimed["worker_type"], "permanent_bot");
        assert_eq!(claimed["assigned_worker"], "bot-1");
    }

    #[test]
    fn a_swarm_event_carries_alpha_and_phoenix_names() {
        let event = WorkforceEventRow {
            id: "evt-1".to_owned(),
            entity_kind: "swarm".to_owned(),
            entity_id: "swm-1".to_owned(),
            seq: 7,
            kind: "swarm.started".to_owned(),
            from_state: Some("planning".to_owned()),
            to_state: Some("running".to_owned()),
            actor: Some("operator".to_owned()),
            message: None,
            payload: "{\"task_id\":\"t-1\",\"bot_id\":\"bot-1\"}".to_owned(),
            created_at: "2026-10-29T00:00:00Z".to_owned(),
        };
        let row = alpha_swarm_event_json(&event);
        assert_eq!(row["sequence"], 7);
        assert_eq!(row["event_type"], "swarm.started");
        assert_eq!(row["kind"], "swarm.started");
        assert_eq!(row["task_id"], "t-1");
        assert_eq!(row["worker"], "bot-1");
        assert_eq!(row["timestamp"], "2026-10-29T00:00:00Z");
    }

    fn bot_row(
        id: &str,
        name: &str,
        paused_reason: Option<&str>,
        paused_at: Option<&str>,
    ) -> BotRow {
        BotRow {
            id: id.to_owned(),
            name: name.to_owned(),
            display_name: None,
            role: "coder".to_owned(),
            state: "active".to_owned(),
            model: None,
            soul: None,
            department: "engineering".to_owned(),
            capabilities: "[]".to_owned(),
            toolsets: "[]".to_owned(),
            skills: "[]".to_owned(),
            budget: None,
            max_concurrency: 1,
            paused_reason: paused_reason.map(str::to_owned),
            paused_at: paused_at.map(str::to_owned),
            last_heartbeat_at: None,
            heartbeat_task_id: None,
            heartbeat_details: None,
            version: 1,
            metadata: None,
            created_at: "2026-12-17T00:00:00Z".to_owned(),
            updated_at: None,
            archived_at: None,
        }
    }

    #[test]
    fn kill_switch_reports_each_paused_bot_with_its_reason() {
        let bots = vec![
            bot_row("bot-1", "Alpha", None, None),
            bot_row(
                "bot-2",
                "Beta",
                Some("maintenance window"),
                Some("2026-12-17T00:00:00Z"),
            ),
            // A pause recorded without a reason still has to surface.
            bot_row("bot-3", "Gamma", None, Some("2026-12-17T01:00:00Z")),
            // The projection calls a bot paused on `paused_reason` alone; the
            // kill-switch read must classify that same row, not drop it.
            bot_row("bot-4", "Delta", Some("quota exhausted"), None),
        ];
        let paused = paused_bots_json(&bots);
        assert_eq!(paused.len(), 3);
        assert!(paused.get("alpha").is_none());
        assert_eq!(paused["beta"]["reason"], json!("maintenance window"));
        assert_eq!(paused["beta"]["id"], json!("bot-2"));
        assert_eq!(paused["gamma"]["reason"], json!("paused by an operator"));
        assert_eq!(paused["delta"]["reason"], json!("quota exhausted"));
        assert_eq!(paused["delta"]["paused_at"], Value::Null);
    }

    #[test]
    fn every_list_limit_follows_one_rule() {
        assert_eq!(resolved_limit(None, 100), 100);
        assert_eq!(resolved_limit(Some(0), 100), 1);
        assert_eq!(resolved_limit(Some(25), 100), 25);
        assert_eq!(resolved_limit(Some(MAX_QUERY_LIMIT), 100), MAX_QUERY_LIMIT);
        assert_eq!(resolved_limit(Some(usize::MAX), 100), MAX_QUERY_LIMIT);
        // A malformed limit is refused by the Query extractor, never defaulted.
        assert!(serde_json::from_value::<LimitQuery>(json!({"limit": "abc"})).is_err());
        assert_eq!(
            serde_json::from_value::<LimitQuery>(json!({"limit": 50}))
                .map(|query| query.resolve(100))
                .unwrap_or_default(),
            50
        );
    }

    #[test]
    fn the_blackboard_read_refuses_filters_it_does_not_implement() {
        // The frontend once sent topic/task_id/since_sequence; `LimitQuery`
        // ignored them, so the caller received the unfiltered window. The
        // route-local query now refuses an unsupported filter.
        for filter in [
            json!({"topic": "status"}),
            json!({"task_id": "task-1"}),
            json!({"since_sequence": 7}),
            json!({"limit": 5, "topic": "status"}),
        ] {
            let refused = serde_json::from_value::<SwarmMessageListQuery>(filter.clone()).is_err();
            assert!(refused, "unsupported filter {filter} must be refused");
        }
        assert_eq!(SWARM_MESSAGES_DEFAULT_LIMIT, 100);
        assert_eq!(
            resolved_limit(None, SWARM_MESSAGES_DEFAULT_LIMIT),
            SWARM_MESSAGES_DEFAULT_LIMIT
        );
        assert_eq!(
            resolved_limit(Some(usize::MAX), SWARM_MESSAGES_DEFAULT_LIMIT),
            MAX_QUERY_LIMIT
        );
        assert_eq!(
            serde_json::from_value::<SwarmMessageListQuery>(json!({"limit": 25}))
                .map(|query| resolved_limit(query.limit, SWARM_MESSAGES_DEFAULT_LIMIT))
                .unwrap_or_default(),
            25
        );
    }

    #[test]
    fn a_dm_accepts_the_published_field_and_its_legacy_alias() {
        let published: DmRequest = serde_json::from_value(
            json!({"to": "helper", "message": "ping"}),
        )
        .unwrap_or_else(|_| DmRequest {
            to: String::new(),
            message: String::new(),
            kind: None,
            swarm_id: None,
            correlation_id: None,
            payload: None,
        });
        assert_eq!(published.to, "helper");
        assert_eq!(published.message, "ping");
        let legacy: DmRequest = serde_json::from_value(
            json!({"target": "helper", "content": "ping"}),
        )
        .unwrap_or_else(|_| DmRequest {
            to: String::new(),
            message: String::new(),
            kind: None,
            swarm_id: None,
            correlation_id: None,
            payload: None,
        });
        assert_eq!(legacy.to, "helper");
        assert_eq!(legacy.message, "ping");
    }

    #[test]
    fn auto_forge_does_not_claim_a_smoke_test_it_never_ran() {
        let bot = bot_row("bot-9", "forged", None, None);
        let body = auto_forge_success_body(&bot, &json!({"id": "bot-9"}), 3, 2, 0.125);
        assert_eq!(body["smoke_tested"], json!(false));
        assert!(
            !body["steps"]
                .as_array()
                .is_some_and(|steps| steps.iter().any(|step| step == "smoke_test")),
            "steps must not claim a smoke_test: {}",
            body["steps"]
        );
        assert_eq!(body["elapsed_seconds"], json!(0.125));
        assert!(body["warnings"][0]
            .as_str()
            .is_some_and(|warning| warning.contains("no smoke probe")));
        assert!(body["reply"]
            .as_str()
            .is_some_and(|reply| !reply.contains("activated")));
    }

    fn page_swarm(id: &str, goal_id: &str) -> phoenix_storage_surrealdb::SwarmRow {
        phoenix_storage_surrealdb::SwarmRow {
            id: id.to_owned(),
            goal_id: goal_id.to_owned(),
            name: None,
            state: "running".to_owned(),
            strategy: "goal_dag".to_owned(),
            max_concurrency: 1,
            budget: None,
            plan_summary: None,
            result: None,
            error: None,
            terminal_reason: None,
            created_at: "2026-12-19T00:00:00Z".to_owned(),
            updated_at: None,
            started_at: None,
            ended_at: None,
        }
    }

    #[test]
    fn a_swarm_page_reads_each_shared_goal_once() {
        let rows = vec![
            page_swarm("swarm-1", "goal-1"),
            page_swarm("swarm-2", "goal-1"),
            page_swarm("swarm-3", "goal-2"),
        ];
        assert_eq!(
            page_goal_ids(&rows),
            vec!["goal-1", "goal-2"],
            "a goal shared by two swarms must be read once for the page, not once per row"
        );
    }

    /// A message repository that echoes what it was addressed with, so a
    /// read/ack test can see the owner id the route actually passed.
    struct AddressedInboxProbe;

    fn unused_probe() -> phoenix_core::PhoenixError {
        phoenix_core::PhoenixError::Unavailable("not used by the addressing probe".into())
    }

    #[async_trait::async_trait]
    impl phoenix_storage_surrealdb::AgentMessageRepository for AddressedInboxProbe {
        fn scoped_to(
            &self,
            _owner_id: &str,
        ) -> std::sync::Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository> {
            std::sync::Arc::new(Self)
        }

        async fn send_agent_message(
            &self,
            _draft: phoenix_storage_surrealdb::AgentMessageDraft<'_>,
        ) -> phoenix_core::Result<AgentMessageRow> {
            Err(unused_probe())
        }

        async fn list_agent_messages(
            &self,
            _swarm_id: Option<&str>,
            _to_bot: Option<&str>,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<AgentMessageRow>> {
            Err(unused_probe())
        }

        async fn bot_inbox(
            &self,
            _bot_id: &str,
            _unread_only: bool,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<AgentMessageRow>> {
            Err(unused_probe())
        }

        async fn mark_agent_message_read(
            &self,
            message_id: &str,
            bot_id: &str,
        ) -> phoenix_core::Result<AgentMessageRow> {
            Ok(inbox_message(&format!("read {message_id} for {bot_id}")))
        }

        async fn ack_agent_message(
            &self,
            message_id: &str,
            bot_id: &str,
        ) -> phoenix_core::Result<AgentMessageRow> {
            Ok(inbox_message(&format!("ack {message_id} for {bot_id}")))
        }

        async fn insert_owner_message(
            &self,
            _message: &AgentMessageRow,
        ) -> phoenix_core::Result<AgentMessageRow> {
            Err(unused_probe())
        }

        async fn list_owner_messages(
            &self,
            _group_id: Option<&str>,
            _participant: Option<&str>,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<AgentMessageRow>> {
            Err(unused_probe())
        }

        async fn get_owner_message(
            &self,
            _message_id: &str,
        ) -> phoenix_core::Result<Option<AgentMessageRow>> {
            Err(unused_probe())
        }

        async fn replace_owner_message(
            &self,
            _message: &AgentMessageRow,
        ) -> phoenix_core::Result<bool> {
            Err(unused_probe())
        }

        async fn delete_owner_message(&self, _message_id: &str) -> phoenix_core::Result<bool> {
            Err(unused_probe())
        }
    }

    /// H3-4: read/ack used the raw path handle as the owner, but rows are
    /// stored as `bot:<id>` - a by-name path never matched. Resolution must
    /// follow the inbox list's id-then-name order and the repository must
    /// always receive the durable id.
    #[tokio::test]
    async fn a_by_name_inbox_read_and_ack_address_the_durable_id() {
        let resolved = resolve_bot_row(
            std::future::ready(Ok(None)),
            std::future::ready(Ok(Some(bot_row("bot-1", "Alpha", None, None)))),
        )
        .await;
        assert_eq!(
            resolved
                .map(|bot| bot.map(|bot| bot.id))
                .map_err(|error| error.to_string()),
            Ok(Some("bot-1".to_owned())),
            "a by-name handle must resolve to the durable record id"
        );
        let preferred = resolve_bot_row(
            std::future::ready(Ok(Some(bot_row("bot-id", "Alpha", None, None)))),
            std::future::ready(Ok(Some(bot_row("bot-name", "Alpha", None, None)))),
        )
        .await;
        assert_eq!(
            preferred
                .map(|bot| bot.map(|bot| bot.id))
                .map_err(|error| error.to_string()),
            Ok(Some("bot-id".to_owned())),
            "the id lookup wins over the name lookup"
        );
        let failed = resolve_bot_row(
            std::future::ready(Err(phoenix_core::PhoenixError::Storage("down".into()))),
            std::future::ready(Ok(Some(bot_row("bot-name", "Alpha", None, None)))),
        )
        .await;
        assert!(
            failed.is_err(),
            "an id lookup failure must not fall back to the name lookup"
        );
        let bot = bot_row("bot-1", "Alpha", None, None);
        let probe = AddressedInboxProbe;
        let read = update_inbox_message(&probe, &bot, "msg-1", InboxAction::Read).await;
        assert_eq!(
            read.map(|row| row.content)
                .map_err(|error| error.to_string()),
            Ok("read msg-1 for bot-1".to_owned()),
            "read must address the durable id, never the path handle"
        );
        let ack = update_inbox_message(&probe, &bot, "msg-1", InboxAction::Ack).await;
        assert_eq!(
            ack.map(|row| row.content)
                .map_err(|error| error.to_string()),
            Ok("ack msg-1 for bot-1".to_owned()),
            "ack must address the durable id, never the path handle"
        );
    }

    /// H3-9: export emitted the budget while import hardcoded `None`/1 and
    /// still answered `imported: true`. A template must round-trip what it
    /// carries, and malformed values must be refused, never dropped.
    #[test]
    fn an_exported_template_round_trips_its_budget_and_concurrency() {
        let mut bot = bot_row("bot-1", "Alpha", None, None);
        bot.budget = Some(r#"{"max_total_tokens":1000,"max_steps":5}"#.to_owned());
        bot.max_concurrency = 3;
        let template = bot_template_json(&bot);
        assert_eq!(
            template_bot_fields(&template),
            Ok(TemplateBotFields {
                budget: Some(Budget {
                    max_total_tokens: Some(1000),
                    max_steps: Some(5),
                    ..Budget::default()
                }),
                max_concurrency: 3,
            }),
            "an exported template must import the budget and concurrency it carries"
        );
        assert_eq!(
            template_bot_fields(&json!({"name": "Beta", "budget": {"max_steps": 2}})),
            Ok(TemplateBotFields {
                budget: Some(Budget {
                    max_steps: Some(2),
                    ..Budget::default()
                }),
                max_concurrency: 1,
            }),
            "a hand-written object budget imports, and an absent concurrency keeps the default of one"
        );
        assert!(
            template_bot_fields(&json!({"name": "Beta", "max_concurrency": "many"})).is_err(),
            "a non-numeric concurrency is refused, not dropped"
        );
        assert!(
            template_bot_fields(&json!({"name": "Beta", "budget": "{not json"})).is_err(),
            "an unparsable budget is refused, not dropped"
        );
    }

    /// H3-10: the inbox and unread count exclude messages from the bot
    /// itself, so a self-DM could be stored (201) and never seen. The write
    /// is refused instead of pretending the message can appear.
    #[test]
    fn a_self_dm_is_refused_because_the_inbox_excludes_its_own_messages() {
        let bot = bot_row("bot-1", "Alpha", None, None);
        let refusal = self_dm_refusal(&bot, "bot-1");
        assert!(refusal.is_some(), "a bot must not DM itself");
        assert!(
            refusal
                .as_deref()
                .is_some_and(|reason| reason.contains("Alpha")),
            "the refusal names the bot it refuses"
        );
        assert!(
            self_dm_refusal(&bot, "bot-2").is_none(),
            "a DM to another bot is still allowed"
        );
    }
}
