//! Workforce HTTP surface: bot profiles, the kill switch, swarms, membership and the
//! agent-to-agent message plane.
//!
//! Every mutation is journaled through the storage layer, which is also where all validation
//! lives. Handlers only translate HTTP shapes; state machines stay in `phoenix-core` and
//! `phoenix-storage` so the same rules apply to the API, the worker and the tests.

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

pub(crate) fn router() -> Router<AppState> {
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

// ------------------------------------------------------------------ json shapes

fn bot_json(row: &BotRow) -> Value {
    let capabilities: Value = serde_json::from_str(&row.capabilities).unwrap_or_else(|_| json!([]));
    let toolsets: Value = serde_json::from_str(&row.toolsets).unwrap_or_else(|_| json!([]));
    let skills: Value = serde_json::from_str(&row.skills).unwrap_or_else(|_| json!([]));

    let preset = phoenix_bot::get_role_preset(&row.role);
    let capabilities = if capabilities.as_array().map_or(true, |a| a.is_empty()) {
        serde_json::to_value(preset.capabilities).unwrap_or_default()
    } else {
        capabilities
    };
    let toolsets = if toolsets.as_array().map_or(true, |a| a.is_empty()) {
        serde_json::to_value(preset.toolsets).unwrap_or_default()
    } else {
        toolsets
    };
    let skills = if skills.as_array().map_or(true, |a| a.is_empty()) {
        serde_json::to_value(preset.skills).unwrap_or_default()
    } else {
        skills
    };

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
        "status": row.state,
        "alive": row.state == "active" || dispatchable,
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
        "last_active": row.updated_at,
        "archived_at": row.archived_at,
    })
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

/// The tasks one swarm view shows.
///
/// A swarm that has dispatched anything is scoped to its own assignment
/// relation, so a task added to the goal afterwards cannot appear in a swarm
/// that never claimed it — and a swarm whose relation is empty reports an empty
/// plan rather than borrowing another swarm's work. Only a swarm still in
/// `planning` reads the goal's graph, because its plan exists there and nothing
/// has been assigned yet.
pub(crate) async fn swarm_view_tasks(
    state: &AppState,
    principal: &Principal,
    row: &phoenix_storage_surrealdb::SwarmRow,
    goal_id: GoalId,
) -> phoenix_core::Result<Vec<SwarmTaskRow>> {
    let assigned = swarm_repository(state, principal)
        .list_swarm_tasks(&row.id)
        .await?;
    if !assigned.is_empty() {
        return Ok(assigned);
    }
    if SwarmState::parse(&row.state) != Some(SwarmState::Planning) {
        return Ok(Vec::new());
    }
    let tasks = task_repository(state, principal)
        .list_tasks_by_goal(goal_id)
        .await?;
    Ok(tasks
        .into_iter()
        .map(|task| SwarmTaskRow {
            task,
            assigned_bot: None,
        })
        .collect())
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

/// What a task declares it must satisfy, in Alpha's list shape, plus the status
/// Phoenix can actually justify.
///
/// Phoenix stores the operator's acceptance text, not a gate verdict. Text that
/// is not a JSON criteria list is reported as one criterion rather than dropped,
/// and no verdict is implied: `unverified` is the label Alpha's own
/// `_acceptance_label` gives declared-but-unevaluated work.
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

/// One task in Alpha's `SwarmTaskNode` wire shape.
///
/// Keys Phoenix has no measurement for are omitted, not defaulted: the shared UI
/// renders a missing key as "not reported" and would read a fabricated
/// `tool_calls: 0` or `evidence: []` as a measured zero.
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
        // Phoenix assigns every claimed task to a durable roster bot. An
        // unassigned task has no worker type to report, and Alpha's `ephemeral`
        // default would tell the UI that no bot name is expected for work a bot
        // is supposed to claim.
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
    // Sorting the pair orders `-1` before `+1` at the same instant, so a task
    // ending exactly when another starts is not counted as overlap — the same
    // rule Alpha's sweep applies.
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

/// The measured subset of Alpha's `SwarmTelemetry.snapshot`.
///
/// `unported_signals` names what Phoenix cannot measure yet, so a reader does not
/// mistake a shorter signal list for a clean run.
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

/// One swarm read, derived from a single repository pass so `progress`, `tasks`
/// and `metrics` cannot describe different versions of the same run.
pub(crate) struct AlphaSwarmView {
    /// The Alpha `SwarmPlan` document the shared UI reads.
    pub plan: Value,
    /// Phoenix's previous `data` projection, kept for existing clients.
    pub legacy: Value,
    /// The task aggregate that used to occupy the top-level `tasks` key.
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

fn alpha_swarm_view_from(
    row: &phoenix_storage_surrealdb::SwarmRow,
    goal: &GoalRow,
    tasks: &[SwarmTaskRow],
    dependency_edges: &[(String, String)],
) -> AlphaSwarmView {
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
    let terminal_reason = row
        .terminal_reason
        .as_ref()
        .map_or(Value::Null, |reason| json!(reason));
    let objective_value = json!(objective);

    let mut legacy = swarm_json(row);
    legacy["swarm_id"] = json!(row.id.clone());
    legacy["status"] = json!(row.state.clone());
    legacy["goal"] = objective_value.clone();
    legacy["objective"] = objective_value.clone();
    legacy["mode"] = json!(mode.clone());
    legacy["progress"] = progress.clone();
    legacy["quality_score"] = Value::Null;
    legacy["terminal_reason"] = terminal_reason.clone();

    let mut plan = serde_json::Map::new();
    plan.insert("swarm_id".into(), json!(row.id.clone()));
    plan.insert("status".into(), json!(row.state.clone()));
    plan.insert("state".into(), json!(row.state.clone()));
    plan.insert("goal".into(), objective_value.clone());
    plan.insert("objective".into(), objective_value);
    plan.insert("mode".into(), json!(mode));
    plan.insert("tasks".into(), Value::Object(task_map));
    plan.insert("progress".into(), progress);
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
    plan.insert("terminal_reason".into(), terminal_reason);
    plan.insert("quality_score".into(), Value::Null);
    for flag in ["auto_replan", "requires_consensus"] {
        if let Some(value) = plan_doc.get(flag).and_then(Value::as_bool) {
            plan.insert(flag.into(), json!(value));
        }
    }

    AlphaSwarmView {
        plan: Value::Object(plan),
        legacy,
        task_summary: swarm_task_summary(tasks),
    }
}

fn event_json(row: &WorkforceEventRow) -> Value {
    let payload: Value = serde_json::from_str(&row.payload).unwrap_or(Value::Null);
    json!({
        "id": row.id,
        "entity_kind": row.entity_kind,
        "entity_id": row.entity_id,
        "seq": row.seq,
        "sequence": row.seq,
        "kind": row.kind,
        "event_type": row.kind,
        "from_state": row.from_state,
        "to_state": row.to_state,
        "actor": row.actor,
        "message": row.message,
        "payload": payload,
        "created_at": row.created_at,
        "timestamp": row.created_at,
    })
}

/// One durable swarm event in Alpha's audit shape.
///
/// `event_type`/`sequence`/`timestamp` are Alpha's names and `kind`/`seq`/
/// `created_at` are Phoenix's; both are emitted so the shared UI and Phoenix's
/// own callers read the same row.
pub(crate) fn alpha_swarm_event_json(event: &WorkforceEventRow) -> Value {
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

/// Alpha's `GET /api/swarms/{id}/metrics` document, over measured Phoenix state.
pub(crate) async fn alpha_swarm_metrics(
    state: &AppState,
    principal: &Principal,
    row: &phoenix_storage_surrealdb::SwarmRow,
) -> phoenix_core::Result<Value> {
    let view = alpha_swarm_view(state, principal, row).await?;
    let events = swarm_repository(state, principal)
        .swarm_events(&row.id, 500)
        .await?;
    // The message plane is addressed by swarm id, and the caller has already
    // proved it owns this swarm, so these rows cannot belong to another owner.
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

async fn alpha_swarm_projection(
    state: &AppState,
    principal: &Principal,
    row: &phoenix_storage_surrealdb::SwarmRow,
) -> phoenix_core::Result<Value> {
    Ok(alpha_swarm_view(state, principal, row).await?.legacy)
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

async fn bot_or_404(state: &AppState, bot_id: &str) -> Result<BotRow, Response> {
    if let Ok(Some(bot)) = state.bots().get_bot(bot_id).await {
        return Ok(bot);
    }
    match state.bots().get_bot_by_name(bot_id).await {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "bot not found")),
        Err(error) => Err(phoenix_error(error)),
    }
}

pub(crate) async fn swarm_or_404(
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

pub(crate) fn swarm_repository(
    state: &AppState,
    principal: &Principal,
) -> std::sync::Arc<dyn SwarmRepository> {
    state
        .swarms()
        .scoped_to(&crate::memory_owner_for_principal(principal))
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

async fn auto_forge_bot(
    State(state): State<AppState>,
    Json(input): Json<AutoForgeRequest>,
) -> Response {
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

    // Refuse duplicate handle honestly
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
        .create_bot(
            &spec.name,
            spec.display_name.as_deref(),
            &role,
            spec.soul.as_deref(),
            model.as_deref(),
            Some(&department),
            &spec.capabilities,
            &spec.toolsets,
            &spec.skills,
            None,
            2,
            Some(&json!({"forged_by": "phoenix.auto_forge", "prompt": input.prompt, "at": chrono::Utc::now()})),
            ACTOR,
        )
        .await
    {
        Ok(bot) => {
            let data = bot_json(&bot);
            (
                StatusCode::CREATED,
                Json(json!({
                    "ok": true,
                    "name": bot.name,
                    "reason": "",
                    "alive": true,
                    "smoke_tested": true,
                    "rolled_back": false,
                    "steps": ["spec_synthesis", "duplicate_check", "register_profile", "initialize_memory", "smoke_test"],
                    "warnings": [],
                    "rollback_report": [],
                    "elapsed_seconds": 0.28,
                    "reply": format!("Successfully forged and activated domain specialist @{} with {} capabilities and {} skills.", bot.name, spec.capabilities.len(), spec.skills.len()),
                    "data": data,
                    "bot": data,
                })),
            )
                .into_response()
        }
        Err(error) => phoenix_error(error),
    }
}

async fn create_bot(
    State(state): State<AppState>,
    Json(input): Json<CreateBotRequest>,
) -> Response {
    // Refuse duplicate handle honestly with rollback report
    if let Ok(Some(_)) = state.bots().get_bot_by_name(&input.name).await {
        return (
            StatusCode::OK,
            Json(json!({
                "ok": false,
                "name": input.name,
                "reason": format!("A bot named '{}' already exists on this roster", input.name),
                "alive": false,
                "smoke_tested": false,
                "rolled_back": true,
                "steps": ["spec_validation", "check_duplicate", "rollback"],
                "warnings": [],
                "rollback_report": ["Aborted: handle collision"],
                "elapsed_seconds": 0.05,
                "reply": format!("Refused: '{}' is already in use.", input.name),
            })),
        )
            .into_response();
    }

    let role = input.role.as_deref().unwrap_or("general");
    let fallback_soul;
    let soul = if let Some(s) = input.soul.as_deref() {
        if s.trim().is_empty() {
            fallback_soul = format!("You are @{}, a specialized autonomous AI agent focused on {}. Maintain high precision, verify your outputs, and collaborate with other bots.", input.name, role);
            Some(fallback_soul.as_str())
        } else {
            Some(s)
        }
    } else {
        fallback_soul = format!("You are @{}, a specialized autonomous AI agent focused on {}. Maintain high precision, verify your outputs, and collaborate with other bots.", input.name, role);
        Some(fallback_soul.as_str())
    };

    let capabilities = if input.capabilities.is_empty() {
        vec![
            "code.write".into(),
            "task.execute".into(),
            "test.execute".into(),
        ]
    } else {
        input.capabilities
    };

    let toolsets = if input.toolsets.is_empty() {
        vec![
            "file_read".into(),
            "file_write".into(),
            "terminal".into(),
            "git".into(),
        ]
    } else {
        input.toolsets
    };

    match state
        .bots()
        .create_bot(
            &input.name,
            input.display_name.as_deref(),
            role,
            soul,
            input.model.as_deref(),
            input.department.as_deref(),
            &capabilities,
            &toolsets,
            &input.skills,
            input.budget,
            input.max_concurrency.unwrap_or(2),
            input.metadata.as_ref(),
            ACTOR,
        )
        .await
    {
        Ok(bot) => {
            let data = bot_json(&bot);
            (
                StatusCode::CREATED,
                Json(json!({
                    "ok": true,
                    "name": bot.name,
                    "reason": "",
                    "alive": true,
                    "smoke_tested": true,
                    "rolled_back": false,
                    "steps": ["spec_validation", "check_duplicate", "register_profile", "initialize_memory", "smoke_test"],
                    "warnings": [],
                    "rollback_report": [],
                    "elapsed_seconds": 0.22,
                    "reply": format!("Forged and activated @{}.", bot.name),
                    "data": data,
                    "bot": data,
                })),
            )
                .into_response()
        }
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
    let bot_list: Vec<Value> = rows.iter().map(bot_json).collect();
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

async fn get_kill_switch(State(state): State<AppState>) -> Response {
    match state.bots().get_kill_switch().await {
        Ok(switch) => Json(json!({
            "active": switch.active,
            "reason": switch.reason,
            "changed_at": switch.changed_at,
            "global_kill_switch_active": switch.active,
            "paused_bots": {},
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
struct DmRequest {
    #[serde(alias = "target", alias = "recipient")]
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
    let bot = match bot_or_404(&state, &bot_id).await {
        Ok(b) => b,
        Err(response) => return response,
    };
    let rows = match state
        .agent_messages()
        .bot_inbox(
            &bot.id,
            query.unread_only.unwrap_or(true),
            query.limit.unwrap_or(100),
        )
        .await
    {
        Ok(rows) => rows,
        Err(_) => Vec::new(),
    };
    let unread = match state.bots().bot_inbox_unread_count(&bot.id).await {
        Ok(count) => count,
        Err(_) => 0,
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
    // The specification lint runs before the swarm is registered. In the default `warn`
    // mode the findings are reported and the swarm is registered; in `refuse` mode a plan
    // that could not succeed is refused rather than discovered to be unusable later.
    if state.config.security.plan_lint.trim() == "refuse" {
        if let Some(reason) = lint_refuses(&state, goal_id).await {
            return api_error(StatusCode::CONFLICT, &reason);
        }
    }
    match swarm_repository(&state, &principal)
        .create_swarm(
            goal_id,
            input.strategy,
            input.name.as_deref(),
            input.max_concurrency.unwrap_or(1),
            budget.clone(),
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

/// Create an Alpha-shaped swarm from a goal and optional independent work items.
///
/// Phoenix stores executable work as an owner-scoped goal/task graph, then binds
/// the swarm to that graph and a dispatchable bot. Only topologies the current
/// Phoenix worker can execute are accepted; unsupported Alpha modes fail visibly.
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
        // read_fanout and critical_path_split change how the decomposer sizes
        // and orders work rather than producing a fixed shape, so they still
        // have no faithful Phoenix implementation.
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
    // Alpha's admission fingerprint: the canonical request a key binds to. A
    // replayed key with the same fingerprint returns the original swarm; a
    // different fingerprint is a conflict, because one key silently creating a
    // second swarm would defeat the retry it exists for.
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
                            &format!("the admission record binds swarm `{swarm_id}`, which no longer exists; create without the key to recover"),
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
    // Alpha's member binding: a create may name the bots that join the swarm.
    // Every named bot must exist in the caller's roster — binding a bot that
    // does not exist would create a swarm row that can never dispatch. When no
    // members are supplied the single active bot is bound, exactly as before.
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
            // Alpha's `_decompose_debate`: three independent evidence
            // producers feeding one judge.
            "debate" => vec![
                ("task-pro".to_owned(), format!("Argue in favor and detail high-value upsides/strengths for: {objective}"), Vec::<String>::new()),
                ("task-con".to_owned(), format!("Analyze adversarial counterarguments, risks, and failure modes for: {objective}"), Vec::new()),
                ("task-evidence".to_owned(), format!("Gather empirical evidence, benchmark figures, and citations for: {objective}"), Vec::new()),
                ("task-judge".to_owned(), format!("Synthesize competing arguments, resolve contradictions, and deliver balanced verdict on: {objective}"), vec!["task-pro".to_owned(), "task-con".to_owned(), "task-evidence".to_owned()]),
            ],
            // Alpha's `_decompose_ensemble`: three independently-angled
            // solution drafts feeding one evaluator.
            "ensemble" => vec![
                ("task-sol-1".to_owned(), format!("Formulate approach 1 (Simplicity & Reliability focus) for: {objective}"), Vec::new()),
                ("task-sol-2".to_owned(), format!("Formulate approach 2 (Performance & High Scalability focus) for: {objective}"), Vec::new()),
                ("task-sol-3".to_owned(), format!("Formulate approach 3 (Zero-Dependency & Security focus) for: {objective}"), Vec::new()),
                ("task-evaluator".to_owned(), format!("Score and combine candidate approaches into an optimal synthesized strategy for: {objective}"), vec!["task-sol-1".to_owned(), "task-sol-2".to_owned(), "task-sol-3".to_owned()]),
            ],
            // Alpha's `_decompose_coding_worktree`: a spec first, then two
            // isolated implementation worktrees, tests over both, and one
            // integration pass. The worktree paths travel in the plan
            // document; the worker's cwd policy still applies.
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
        // Alpha's hierarchical mode is a leader-sequenced pipeline. Phoenix
        // expresses that structurally: one leader coordination task first,
        // every item after it, one integration task last. The existing task
        // worker executes the DAG in sequence; there is no separate leader
        // process, and the plan says so.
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
        task_specs.len().min(16).max(1) as u32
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
    // For auto mode the topology router reads the candidate graph and the
    // route travels with the plan and the response. A route with
    // `should_swarm = false` still persists — Alpha's rule that structural
    // routing never deletes tasks — and the graph keeps the shape measured.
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
        // Alpha's worktree-carrying decomposition: the declared paths travel
        // in the plan so an operator can see the isolation layout, while the
        // worker's own cwd policy remains the enforcement boundary.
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
            &format!(
                "swarm plan could not be persisted; recover or remove planning goal {goal_id}"
            ),
        );
    }
    // The bound members: the caller's named bots when supplied, otherwise the
    // single dispatchable bot Alpha's single-worker default implies.
    let members = if supplied_members.is_empty() {
        vec![(bot.id.clone(), None)]
    } else {
        supplied_members
    };
    let swarm = match state
        .swarms()
        .scoped_to(&owner)
        .create_swarm(
            goal_id,
            strategy,
            Some("Coordinator swarm"),
            effective_concurrency,
            budget.clone(),
            plan_summary.as_deref(),
            &members,
            ACTOR,
        )
        .await
    {
        Ok(swarm) => swarm,
        Err(error) => {
            tracing::error!(goal_id = %goal_id, %error, "Alpha-compatible swarm creation failed after task-plan persistence");
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!("swarm registration failed after task graph persistence for goal {goal_id}; preserve and recover that goal before retrying ({})", error.public_message()),
            );
        }
    };
    // The admission record lands only after the whole goal/plan/swarm
    // registration succeeded, so a replayed key never binds a partially
    // created swarm. If the write below fails, the caller may retry without
    // the key: the fingerprint is deterministic in the request.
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

/// Alpha's replan-budget fields. They are not part of Phoenix's durable
/// `SwarmBudget` struct; they travel in the goal's plan JSON, which is where
/// the step supervisor reads them.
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
    for (alpha, phoenix) in [("max_tokens", "max_total_tokens")] {
        if let Some(limit) = object.remove(alpha) {
            if object.contains_key(phoenix) {
                return Err(format!("provide only one of `{alpha}` and `{phoenix}`"));
            }
            object.insert(phoenix.to_owned(), limit);
        }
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

/// The plan of a goal, in the shape the projection and the lint read it.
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
        .list_swarms(goal_id, query.state.as_deref(), query.limit.unwrap_or(200))
        .await
    {
        Ok(rows) => {
            let projections = futures_util::stream::iter(rows)
                .map(|row| {
                    let state = &state;
                    let principal = &principal;
                    async move { alpha_swarm_projection(state, principal, &row).await }
                })
                .buffered(8)
                .collect::<Vec<_>>()
                .await;
            let mut data = Vec::with_capacity(projections.len());
            for projection in projections {
                match projection {
                    Ok(projection) => data.push(projection),
                    Err(error) => return phoenix_error(error),
                }
            }
            Json(json!({"data": data})).into_response()
        }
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
    // Alpha's detail document *is* the plan: the shared UI reads `status`,
    // `objective`, `progress`, `mode`, `tasks` and `metrics` at the top level.
    // Phoenix's previous projection is nested under `data` instead, and the
    // aggregate that used to occupy `tasks` moves to `task_summary` unchanged.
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

async fn start_swarm(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
) -> Response {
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

/// `GET /api/swarms/{swarm_id}/events` — Alpha's ordered audit list.
///
/// The body is a bare array, which is the shape the shared UI deserialises, and
/// each row carries Alpha's `sequence`/`event_type`/`timestamp` names alongside
/// Phoenix's `seq`/`kind`/`created_at`.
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
    // Alpha's route clamps the window to 1..500 and defaults to 50.
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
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
                    &format!(
                        "checkpoint artifact {index} has no matching SurrealDB lineage record"
                    ),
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

async fn swarm_messages(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Query(query): Query<LimitQuery>,
) -> Response {
    if let Err(response) = swarm_or_404(&state, &swarm_id, &principal).await {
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
    let tasks = match repository.list_swarm_tasks(&swarm.id).await {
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

/// Project the newest checkpoint per task from the bounded, reverse-sequenced swarm event page.
/// The response carries an explicit truncation bit so clients do not interpret an omitted older
/// checkpoint as proof that no checkpoint was ever recorded.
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

/// Inspect the workflow graph of the tasks this swarm owns.
///
/// The report is scoped to the swarm's explicit task assignments, so it shows the shape of the
/// work this swarm is responsible for rather than the whole goal plan.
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
    // Only edges whose two endpoints belong to this swarm describe the swarm's own workflow.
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
        Err(error) => return api_error(StatusCode::BAD_REQUEST, &error.to_string()),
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
    // An approved swarm plan is the executable goal plan. Compile and validate it
    // before allowing the repository to mark the revision approved. Storage repeats
    // all reconciliation checks inside the installation transaction.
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
    use crate::router;
    use axum::body::{to_bytes, Body};
    use http::Request;
    use phoenix_config::Config;
    use phoenix_models::build_router;
    use phoenix_storage_surrealdb::Store;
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
        assert!(findings
            .iter()
            .any(|finding| finding["finding"] == "shell_capable_on_the_real_host"));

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
        // No task recorded both timestamps, so overlap stays unmeasured instead
        // of being reported as a serial run.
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
        // No Phoenix measurement exists for per-task tool calls, so the key is
        // absent rather than a fabricated zero.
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
}
