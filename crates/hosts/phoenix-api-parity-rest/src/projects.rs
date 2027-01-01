use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::capability_ledger::{CapabilityLedger, LedgerRecord};

use super::{
    bad, conflict, created, ledger_for, load, map_error, mutate_and_journal, new_id, not_found, ok,
    record_json, required_str,
};
use crate::AppState;

const PERPETUAL: &str = "project_perpetual";
const META: &str = "project_meta_compiler";
const SELF_CONFIG: &str = "project_self_config";
const RSI: &str = "project_rsi";
const AVO: &str = "project_avo";

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{project_id}/perpetual/status",
            get(perpetual_status),
        )
        .route(
            "/api/projects/{project_id}/perpetual/start",
            post(perpetual_start),
        )
        .route(
            "/api/projects/{project_id}/perpetual/stop",
            post(perpetual_stop),
        )
        .route(
            "/api/projects/{project_id}/perpetual/heartbeat",
            post(perpetual_heartbeat),
        )
        .route(
            "/api/projects/{project_id}/perpetual/discover",
            post(perpetual_discover),
        )
        .route(
            "/api/projects/{project_id}/perpetual/consolidate",
            post(perpetual_consolidate),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/compile",
            post(meta_compile),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/lineage",
            get(meta_lineage),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/benchmark",
            post(meta_benchmark),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/hotswap",
            post(meta_hotswap),
        )
        .route(
            "/api/projects/{project_id}/meta-compiler/rollback",
            post(meta_rollback),
        )
        .route(
            "/api/projects/{project_id}/self-config/status",
            get(self_config_status),
        )
        .route(
            "/api/projects/{project_id}/self-config/infer",
            post(self_config_infer),
        )
        .route(
            "/api/projects/{project_id}/self-config/tune",
            post(self_config_tune),
        )
        .route("/api/projects/{project_id}/rsi/cycle", post(rsi_cycle))
        .route("/api/projects/{project_id}/rsi/status", get(rsi_status))
        .route("/api/projects/{project_id}/avo/lineage", get(avo_lineage))
        .route(
            "/api/projects/{project_id}/perpetual/goals",
            get(perpetual_goals).post(add_perpetual_goal),
        )
        .route("/api/projects/{project_id}/avo/iterate", post(avo_iterate))
}

async fn load_or_init(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    collection: &str,
    project_id: &str,
    state: &str,
    initial: Value,
) -> Result<LedgerRecord, Response> {
    for attempt in 0..2 {
        match ledger
            .get(collection, project_id)
            .await
            .map_err(map_error)?
        {
            Some(record) => return Ok(record),
            None => match ledger
                .put(collection, project_id, state, initial.clone(), Some(0))
                .await
            {
                Ok(record) => return Ok(record),
                Err(phoenix_core::PhoenixError::Invalid(message))
                    if message.starts_with("version_conflict") && attempt == 0 =>
                {
                    continue;
                }
                Err(error) => return Err(map_error(error)),
            },
        }
    }
    Err(conflict(
        "the project capability record was created concurrently; retry the request",
    ))
}

fn entries(record: &LedgerRecord, key: &str) -> Vec<Value> {
    record
        .body
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Read a project capability record without creating one.
///
/// A GET reports what exists; it must never initialize state. A missing record
/// is an honest empty view of a feature this project has not used yet, not a
/// reason to persist one.
async fn load_existing(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    collection: &str,
    project_id: &str,
) -> Result<Option<LedgerRecord>, Response> {
    ledger.get(collection, project_id).await.map_err(map_error)
}

fn push(body: &mut Value, key: &str, entry: Value) {
    if !body.get(key).map(Value::is_array).unwrap_or(false) {
        body[key] = Value::Array(Vec::new());
    }
    body[key]
        .as_array_mut()
        .expect("array is ensured above")
        .push(entry);
}

fn perpetual_initial(project_id: &str) -> Value {
    let now = crate::routes::iso_now();
    let default_goal_id = new_id("goal");
    json!({
        "project_id": project_id,
        "interval_seconds": 900,
        "started_at": Value::Null,
        "stopped_at": Value::Null,
        "heartbeat_at": Value::Null,
        "heartbeats": 0,
        "active_goal_id": default_goal_id,
        "goals": [{
            "goal_id": default_goal_id,
            "title": "Continuous World-Class System Evolution & Self-Healing",
            "description": "Autonomous goal pursuit: discover tasks, benchmark architectures, and heal regressions perpetually.",
            "priority": 1,
            "status": "active",
            "progress_percent": 0.0,
            "subtasks": [],
            "created_at": now,
            "updated_at": now,
        }],
        "discoveries": [],
        "consolidations": [],
        "stagnation_incidents": [],
    })
}

async fn perpetual_status(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    match load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        Ok(record) => {
            let goals: Vec<Value> = entries(&record, "goals")
                .iter()
                .map(perpetual_goal_contract)
                .collect();
            let active_goal_id = record.body.get("active_goal_id").and_then(Value::as_str);
            let active_goal = goals
                .iter()
                .find(|goal| goal.get("goal_id").and_then(Value::as_str) == active_goal_id)
                .cloned()
                .or_else(|| goals.last().cloned())
                .unwrap_or(Value::Null);
            let stored_discoveries = entries(&record, "discoveries");
            let tasks: Vec<Value> = stored_discoveries
                .iter()
                .map(perpetual_task_contract)
                .collect();
            let all_incidents = entries(&record, "stagnation_incidents");
            let incidents: Vec<Value> = all_incidents.iter().rev().take(5).cloned().collect();
            let consolidations = entries(&record, "consolidations");
            let task_count = stored_discoveries.len();
            let completed_tasks = tasks
                .iter()
                .filter(|task| task.get("status").and_then(Value::as_str) == Some("completed"))
                .count();
            let completed_goal_tasks = tasks
                .iter()
                .filter(|task| {
                    task.get("goal_id").and_then(Value::as_str) == active_goal_id
                        && task.get("status").and_then(Value::as_str) == Some("completed")
                })
                .count();
            let active_goal_task_count = tasks
                .iter()
                .filter(|task| task.get("goal_id").and_then(Value::as_str) == active_goal_id)
                .count();
            let computed_goal_progress = if active_goal_task_count == 0 {
                active_goal
                    .get("progress_percent")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
            } else {
                (completed_goal_tasks as f64 / active_goal_task_count as f64) * 100.0
            };
            let mut active_goal = active_goal;
            if let Some(goal) = active_goal.as_object_mut() {
                goal.insert("progress_percent".into(), json!(computed_goal_progress));
            }
            let state = match record.state.as_str() {
                "running" => "running",
                "paused" => "paused",
                _ => "stopped",
            };
            let heartbeat_at = record
                .body
                .get("heartbeat_at")
                .cloned()
                .unwrap_or(Value::Null);
            let last_heartbeat_at = if heartbeat_at.is_null() {
                record
                    .body
                    .get("started_at")
                    .cloned()
                    .unwrap_or(Value::Null)
            } else {
                heartbeat_at
            };
            ok(json!({
                "project_id": project_id,
                "state": state,
                "running": state == "running",
                "telemetry": {
                    "state": state,
                    "heartbeat_count": record.body.get("heartbeats").and_then(Value::as_u64).unwrap_or(0),
                    "uptime_seconds": 0.0,
                    "active_goals_count": goals.iter().filter(|goal| goal.get("status").and_then(Value::as_str) == Some("active")).count(),
                    "total_tasks_discovered": task_count,
                    "tasks_completed_count": completed_tasks,
                    "stagnation_incidents_recovered": all_incidents.iter().filter(|incident| incident.get("resolved").and_then(Value::as_bool) == Some(true)).count(),
                    "consolidation_cycles_completed": consolidations.len(),
                    "last_heartbeat_at": last_heartbeat_at,
                },
                "active_goal": active_goal,
                "all_goals": goals,
                "tasks": tasks,
                "stagnation_incidents": incidents,
                "latest_consolidation": consolidations.last().cloned().unwrap_or(Value::Null),
                "execution_mode": "operator_triggered",
                "continuous_supervision": false,
                "task_executor_available": false,
            }))
        }
        Err(response) => response,
    }
}

fn perpetual_goal_contract(goal: &Value) -> Value {
    let goal_id = goal
        .get("goal_id")
        .or_else(|| goal.get("id"))
        .cloned()
        .unwrap_or(Value::Null);
    let created_at = goal
        .get("created_at")
        .or_else(|| goal.get("added_at"))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "goal_id": goal_id,
        "title": goal.get("title").cloned().unwrap_or(Value::Null),
        "description": goal.get("description").cloned().unwrap_or(json!("")),
        "priority": goal.get("priority").cloned().unwrap_or(json!(1)),
        "status": goal.get("status").or_else(|| goal.get("state")).cloned().unwrap_or(json!("active")),
        "progress_percent": goal.get("progress_percent").cloned().unwrap_or(json!(0.0)),
        "subtasks": goal.get("subtasks").cloned().unwrap_or(json!([])),
        "created_at": created_at,
        "updated_at": goal.get("updated_at").cloned().or_else(|| goal.get("created_at").cloned()).unwrap_or(Value::Null),
    })
}

fn perpetual_task_contract(task: &Value) -> Value {
    let task_id = task
        .get("task_id")
        .or_else(|| task.get("id"))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "task_id": task_id,
        "goal_id": task.get("goal_id").cloned().unwrap_or(Value::Null),
        "title": task.get("title").or_else(|| task.get("note")).cloned().unwrap_or(Value::Null),
        "source": task.get("source").cloned().unwrap_or(json!("operator")),
        "status": task.get("status").or_else(|| task.get("state")).cloned().unwrap_or(json!("discovered")),
        "priority": task.get("priority").cloned().unwrap_or(json!(5)),
        "details": task.get("details").cloned().unwrap_or_else(|| json!({"note": task.get("note").cloned().unwrap_or(Value::Null)})),
        "created_at": task.get("created_at").or_else(|| task.get("at")).cloned().unwrap_or(Value::Null),
    })
}

async fn perpetual_start(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let interval = match body.get("interval_seconds") {
        None | Some(Value::Null) => 900,
        Some(value) => match value
            .as_i64()
            .filter(|interval| (30..=86_400).contains(interval))
        {
            Some(interval) => interval,
            None => return bad("`interval_seconds` must be an integer from 30 through 86400"),
        },
    };
    let goals: Vec<String> = match body.get("goals") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(goals)) => {
            let mut parsed = Vec::with_capacity(goals.len());
            for goal in goals {
                match goal.as_str().map(str::trim).filter(|goal| !goal.is_empty()) {
                    Some(goal) if goal.chars().count() <= 300 => parsed.push(goal.to_owned()),
                    _ => return bad(
                        "each `goals` item must be a non-empty string of at most 300 characters",
                    ),
                }
            }
            parsed
        }
        Some(_) => return bad("`goals` must be an array of non-empty strings"),
    };
    if let Err(response) = load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let started_goal_ids = std::sync::Mutex::new(Vec::<String>::new());
    let started = match mutate_and_journal(
        &ledger,
        PERPETUAL,
        &project_id,
        Some("running"),
        Some(&["stopped", "paused"]),
        "perpetual_started",
        |_value| json!({"interval_seconds": interval, "goals": goals, "goal_ids": started_goal_ids.lock().expect("goal ids").clone()}),
        |value| {
            started_goal_ids.lock().expect("goal ids").clear();
            value["started_at"] = json!(crate::routes::iso_now());
            value["stopped_at"] = Value::Null;
            value["heartbeat_at"] = json!(crate::routes::iso_now());
            if value.get("heartbeats").and_then(Value::as_u64).unwrap_or(0) == 0 {
                value["heartbeats"] = json!(1);
            }
            value["interval_seconds"] = json!(interval);
            if !goals.is_empty() {
                let mut new_goals = Vec::with_capacity(goals.len());
                for title in &goals {
                    let goal_id = new_id("goal");
                    started_goal_ids.lock().expect("goal ids").push(goal_id.clone());
                    new_goals.push(json!({
                        "goal_id": goal_id,
                        "title": title,
                        "description": "",
                        "priority": 1,
                        "status": "active",
                        "progress_percent": 0.0,
                        "subtasks": [],
                        "created_at": crate::routes::iso_now(),
                        "updated_at": crate::routes::iso_now(),
                    }));
                }
                for goal in new_goals {
                    push(value, "goals", goal);
                }
                let last_started = started_goal_ids.lock().expect("goal ids").last().cloned();
                if let Some(active_goal_id) = last_started {
                    value["active_goal_id"] = json!(active_goal_id);
                }
            }
            Ok(())
        },
    )
    .await
    {
        Ok(started) => started,
        Err(response) => return response,
    };
    ok(json!({"project_id": project_id, "state": started.state}))
}

async fn perpetual_stop(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let reason = match body.get("reason") {
        None | Some(Value::Null) => "operator request".to_owned(),
        Some(Value::String(reason))
            if !reason.trim().is_empty() && reason.chars().count() <= 500 =>
        {
            reason.trim().to_owned()
        }
        Some(Value::String(_)) => return bad("`reason` must contain 1 through 500 characters"),
        Some(_) => return bad("`reason` must be a string"),
    };
    let stopped = match mutate_and_journal(
        &ledger,
        PERPETUAL,
        &project_id,
        Some("stopped"),
        Some(&["running"]),
        "perpetual_stopped",
        |_value| json!({"reason": reason}),
        |value| {
            value["stopped_at"] = json!(crate::routes::iso_now());
            value["stop_reason"] = json!(reason);
            Ok(())
        },
    )
    .await
    {
        Ok(stopped) => stopped,
        Err(response) => return response,
    };
    ok(json!({"project_id": project_id, "state": stopped.state}))
}

async fn perpetual_heartbeat(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let note = body.get("note").and_then(Value::as_str).map(str::to_owned);
    if body.get("note").is_some() && note.is_none() {
        return bad("`note` must be a string when supplied");
    }
    if let Some(note) = &note {
        if note.trim().is_empty() || note.chars().count() > 2000 {
            return bad("`note` must contain 1 through 2000 characters");
        }
    }
    let beats = std::sync::Mutex::new(0i64);
    let updated = match mutate_and_journal(
        &ledger,
        PERPETUAL,
        &project_id,
        None,
        Some(&["running"]),
        "perpetual_heartbeat",
        |_value| json!({"beats": *beats.lock().expect("beats"), "note": note}),
        |value| {
            *beats.lock().expect("beats") =
                value.get("heartbeats").and_then(Value::as_i64).unwrap_or(0) + 1;
            value["heartbeats"] = json!(*beats.lock().expect("beats"));
            value["heartbeat_at"] = json!(crate::routes::iso_now());
            if let Some(note) = &note {
                push(
                    value,
                    "heartbeat_notes",
                    json!({"note": note, "at": crate::routes::iso_now()}),
                );
            }
            Ok(())
        },
    )
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let active_goal_id = updated.body.get("active_goal_id").and_then(Value::as_str);
    let goal_progress = entries(&updated, "goals")
        .iter()
        .find(|goal| {
            goal.get("goal_id")
                .or_else(|| goal.get("id"))
                .and_then(Value::as_str)
                == active_goal_id
        })
        .and_then(|goal| goal.get("progress_percent"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    ok(json!({
        "project_id": project_id,
        "heartbeat": beats,
        "state": updated.state,
        "advanced_task": Value::Null,
        "execution_note": "No task executor is configured; this heartbeat did not execute or complete tasks.",
        "stagnation_incident": Value::Null,
        "consolidation_report": Value::Null,
        "goal_progress_percent": goal_progress,
        "timestamp": updated.body.get("heartbeat_at").cloned().unwrap_or(Value::Null),
        "continuous_supervision": false,
        "task_executor_available": false,
    }))
}
async fn perpetual_discover(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let manual_note = match parse_manual_note(&body) {
        Ok(note) => note,
        Err(message) => return bad(message),
    };
    let source = if manual_note.is_some() {
        body.get("source")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|source| !source.is_empty())
            .unwrap_or("operator")
            .to_owned()
    } else {
        "project_goal".to_owned()
    };
    if let Err(response) = load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let project_repository = state
        .project_repository
        .clone()
        .unwrap_or_else(|| std::sync::Arc::new(state.store.clone()))
        .scoped_to(&super::owner(&principal));
    let candidates: Vec<Value> = if let Some(note) = manual_note {
        vec![json!({
            "task_id": new_id("task"),
            "title": note,
            "source": body.get("source").and_then(Value::as_str).unwrap_or("operator"),
            "status": "discovered",
            "priority": body.get("priority").and_then(Value::as_u64).filter(|priority| (1..=10).contains(priority)).unwrap_or(5),
            "details": {"note": note},
            "created_at": crate::routes::iso_now(),
        })]
    } else {
        let goals = match project_repository
            .list_domain_rows("goals", &project_id)
            .await
        {
            Ok(goals) => goals,
            Err(error) => return map_error(error),
        };
        let current_goal_id = match load(&ledger, PERPETUAL, &project_id).await {
            Ok(record) => record
                .body
                .get("active_goal_id")
                .cloned()
                .unwrap_or_else(|| json!(project_id)),
            Err(response) => return response,
        };
        goals
            .into_iter()
            .filter_map(|goal| {
                let state = goal.get("state").and_then(Value::as_str).unwrap_or("open");
                if matches!(state, "completed" | "archived" | "cancelled" | "done") {
                    return None;
                }
                let id = goal.get("id")?.as_str()?;
                let title = goal.get("title")?.as_str()?.trim();
                if title.is_empty() {
                    return None;
                }
                Some(json!({
                    "task_id": new_id("task"),
                    "source_goal_id": id,
                    "goal_id": current_goal_id,
                    "title": title,
                    "source": "project_goal",
                    "status": "discovered",
                    "priority": 5,
                    "details": {
                        "project_goal_id": id,
                        "project_goal_state": state,
                        "description": goal.get("description").cloned().unwrap_or(Value::Null),
                    },
                    "created_at": goal.get("created_at").cloned().unwrap_or_else(|| json!(crate::routes::iso_now())),
                }))
            })
            .collect()
    };
    let mut current = match load(&ledger, PERPETUAL, &project_id).await {
        Ok(current) => current,
        Err(response) => return response,
    };
    for attempt in 0..2 {
        let existing = entries(&current, "discoveries");
        let known_ids: std::collections::HashSet<String> = existing
            .iter()
            .filter_map(|task| {
                task.get("source_goal_id")
                    .or_else(|| task.get("task_id"))
                    .or_else(|| task.get("id"))
            })
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let discovered: Vec<Value> = candidates
            .iter()
            .filter(|task| {
                let id = task
                    .get("source_goal_id")
                    .or_else(|| task.get("task_id"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if task.get("source_goal_id").is_some() {
                    !known_ids.contains(id)
                } else {
                    let title = task
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    !known_ids.contains(id)
                        && !existing.iter().any(|stored| {
                            stored.get("source_goal_id").is_none()
                                && stored.get("title").or_else(|| stored.get("note"))
                                    == Some(&Value::String(title.to_owned()))
                        })
                }
            })
            .cloned()
            .collect();
        if discovered.is_empty() {
            if let Err(error) = ledger
                .append_event(
                    PERPETUAL,
                    &project_id,
                    "perpetual_discovery_scanned",
                    json!({"source": source, "discovered_count": 0}),
                )
                .await
            {
                return map_error(error);
            }
            return ok(json!({"discovered_count": 0, "tasks": [], "source": source}));
        }
        let mut updated_body = current.body.clone();
        for task in &discovered {
            push(&mut updated_body, "discoveries", task.clone());
            if task.get("source_goal_id").is_some() {
                let active_goal_id = task.get("goal_id").cloned().unwrap_or(Value::Null);
                if let Some(goal) = updated_body
                    .get_mut("goals")
                    .and_then(Value::as_array_mut)
                    .and_then(|goals| {
                        goals.iter_mut().find(|goal| {
                            goal.get("goal_id").or_else(|| goal.get("id")) == Some(&active_goal_id)
                        })
                    })
                {
                    let task_id = task.get("task_id").cloned().unwrap_or(Value::Null);
                    let already_present = goal
                        .get("subtasks")
                        .and_then(Value::as_array)
                        .is_some_and(|items| items.iter().any(|item| item == &task_id));
                    if !already_present {
                        goal["subtasks"]
                            .as_array_mut()
                            .expect("subtasks initialized")
                            .push(task_id);
                    }
                    goal["updated_at"] = json!(crate::routes::iso_now());
                }
            }
        }
        updated_body["last_discovery_at"] = json!(crate::routes::iso_now());
        match ledger
            .put_and_append_event(
                PERPETUAL,
                &project_id,
                &current.state,
                updated_body,
                Some(current.version),
                "perpetual_discovery",
                json!({"source": source, "discovered_count": discovered.len()}),
            )
            .await
        {
            Ok((_updated, _event)) => {
                return ok(json!({
                    "discovered_count": discovered.len(),
                    "tasks": discovered,
                    "source": source,
                }));
            }
            Err(phoenix_core::PhoenixError::Invalid(message))
                if message.starts_with("version_conflict") && attempt == 0 =>
            {
                current = match ledger.get(PERPETUAL, &project_id).await {
                    Ok(Some(record)) => record,
                    Ok(None) => return not_found(format!("perpetual project `{project_id}`")),
                    Err(error) => return map_error(error),
                };
            }
            Err(error) => return map_error(error),
        }
    }
    conflict(format!(
        "project discoveries for `{project_id}` changed concurrently; retry"
    ))
}

fn parse_manual_note(body: &Value) -> Result<Option<String>, &'static str> {
    match body.get("note") {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(note)) if !note.trim().is_empty() => Ok(Some(note.trim().to_owned())),
        Some(Value::String(_)) => Err("`note` must not be empty when supplied"),
        Some(_) => Err("`note` must be a string when supplied"),
    }
}

async fn perpetual_consolidate(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let note = body.get("note").and_then(Value::as_str).map(str::to_owned);
    if body.get("note").is_some() && note.is_none() {
        return bad("`note` must be a string when supplied");
    }
    if let Some(note) = &note {
        if note.trim().is_empty() || note.chars().count() > 2000 {
            return bad("`note` must contain 1 through 2000 characters");
        }
    }
    let current = match load(&ledger, PERPETUAL, &project_id).await {
        Ok(current) => current,
        Err(response) => return response,
    };
    if current.state != "running" {
        return conflict("consolidation requires a running perpetual loop");
    }
    let scope = crate::routes::projects::project_memory_scope(&principal, &project_id);
    let service = match crate::routes::agent_memory::consolidation_service(&state) {
        Ok(service) => service,
        Err(response) => return response,
    };
    let proposal = match service.plan(&scope).await {
        Ok(proposal) => proposal,
        Err(error) => return map_error(error),
    };
    let memory_report = match service
        .apply(&proposal.id, Some("perpetual project consolidation"))
        .await
    {
        Ok(report) => report,
        Err(error) => return map_error(error),
    };
    let mut consolidated = 0usize;
    let consolidation_id = new_id("cons");
    let mut updated_body = current.body.clone();
    if let Some(discoveries) = updated_body
        .get_mut("discoveries")
        .and_then(Value::as_array_mut)
    {
        for discovery in discoveries {
            if discovery.get("state").and_then(Value::as_str) == Some("open") {
                discovery["state"] = json!("consolidated");
                discovery["consolidated_at"] = json!(crate::routes::iso_now());
                consolidated += 1;
            }
        }
    }
    push(
        &mut updated_body,
        "consolidations",
        json!({
            "id": consolidation_id,
            "note": note,
            "discoveries": consolidated,
            "at": crate::routes::iso_now(),
        }),
    );
    let updated = match ledger
        .put_and_append_event(
            PERPETUAL,
            &project_id,
            &current.state,
            updated_body,
            Some(current.version),
            "perpetual_consolidation",
            json!({
                "consolidation_id": consolidation_id,
                "discoveries": consolidated,
                "memory_scope": scope,
                "memory_proposal_id": proposal.id,
                "memory_promoted": memory_report.promoted,
                "memory_expired": memory_report.expired,
                "memory_linked": memory_report.linked,
            }),
        )
        .await
    {
        Ok((updated, _event)) => updated,
        Err(error) => return map_error(error),
    };
    let mut value = record_json(&updated);
    value["consolidated"] = json!(consolidated);
    value["memory_consolidation"] = json!({
        "scope": scope,
        "proposal_id": proposal.id,
        "promoted": memory_report.promoted,
        "expired": memory_report.expired,
        "superseded": memory_report.superseded,
        "linked": memory_report.linked,
        "skipped": memory_report.skipped,
    });
    ok(value)
}

async fn perpetual_goals(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    match load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        Ok(record) => ok(json!({
            "project_id": project_id,
            "running": record.state == "running",
            "goals": entries(&record, "goals"),
        })),
        Err(response) => response,
    }
}

fn meta_initial(project_id: &str) -> Value {
    json!({
        "project_id": project_id,
        "active_revision": Value::Null,
        "next_revision": 1,
        "revisions": [],
        "benchmarks": [],
        "hotswaps": [],
    })
}

async fn meta_compile(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    if let Err(response) = load_or_init(
        &ledger,
        META,
        &project_id,
        "uncompiled",
        meta_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let bundle = body.get("bundle").cloned().unwrap_or(Value::Null);
    let label = body.get("label").and_then(Value::as_str).map(str::to_owned);
    let mut current = match load(&ledger, META, &project_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    let mut revision = 0i64;
    let mut updated = None;
    for attempt in 0..2 {
        let mut body = current.body.clone();
        revision = body
            .get("next_revision")
            .and_then(Value::as_i64)
            .unwrap_or(1);
        body["next_revision"] = json!(revision + 1);
        push(
            &mut body,
            "revisions",
            json!({
                "revision": revision,
                "label": label,
                "bundle": bundle,
                "state": "compiled",
                "compiled_at": crate::routes::iso_now(),
            }),
        );
        match ledger
            .put_and_append_event(
                META,
                &project_id,
                "compiled",
                body,
                Some(current.version),
                "meta_compiled",
                json!({"revision": revision}),
            )
            .await
        {
            Ok((record, _)) => {
                updated = Some(record);
                break;
            }
            Err(phoenix_core::PhoenixError::Invalid(message))
                if message.starts_with("version_conflict") && attempt == 0 =>
            {
                current = match ledger.get(META, &project_id).await {
                    Ok(Some(record)) => record,
                    Ok(None) => return not_found(format!("meta compiler project `{project_id}`")),
                    Err(error) => return map_error(error),
                };
            }
            Err(error) => return map_error(error),
        }
    }
    let updated = match updated {
        Some(record) => record,
        None => {
            return conflict(format!(
                "meta compiler project `{project_id}` changed concurrently; retry"
            ))
        }
    };
    let mut value = record_json(&updated);
    value["compiled_revision"] = json!(revision);
    ok(value)
}

async fn meta_lineage(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let record = match load_existing(&ledger, META, &project_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    ok(meta_lineage_body(&project_id, record.as_ref()))
}

fn meta_lineage_body(project_id: &str, record: Option<&LedgerRecord>) -> Value {
    let Some(record) = record else {
        return json!({
            "project_id": project_id,
            "active_revision": Value::Null,
            "revisions": [],
            "benchmarks": [],
            "hotswaps": [],
        });
    };
    json!({
        "project_id": project_id,
        "active_revision": record.body.get("active_revision").cloned().unwrap_or(Value::Null),
        "revisions": entries(record, "revisions"),
        "benchmarks": entries(record, "benchmarks"),
        "hotswaps": entries(record, "hotswaps"),
    })
}

fn meta_has_revision(record: &LedgerRecord, revision: i64) -> bool {
    record
        .body
        .get("revisions")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items
                .iter()
                .any(|item| item.get("revision").and_then(Value::as_i64) == Some(revision))
        })
}

fn meta_has_benchmark(record: &LedgerRecord, revision: i64) -> bool {
    record
        .body
        .get("benchmarks")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items
                .iter()
                .any(|item| item.get("revision").and_then(Value::as_i64) == Some(revision))
        })
}

async fn update_meta_record_with_retry(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    project_id: &str,
    validate_current: impl Fn(&LedgerRecord) -> Result<(), Response>,
    event_kind: &str,
    event_body: Value,
    update_body: impl Fn(&mut Value),
) -> Result<LedgerRecord, Response> {
    let mut updated = None;
    for attempt in 0..2 {
        let current = match ledger.get(META, project_id).await {
            Ok(Some(record)) => record,
            Ok(None) => return Err(not_found(format!("meta compiler project `{project_id}`"))),
            Err(error) => return Err(map_error(error)),
        };
        validate_current(&current)?;
        let mut body = current.body.clone();
        update_body(&mut body);
        match ledger
            .put_and_append_event(
                META,
                project_id,
                &current.state,
                body,
                Some(current.version),
                event_kind,
                event_body.clone(),
            )
            .await
        {
            Ok((record, _)) => {
                updated = Some(record);
                break;
            }
            Err(phoenix_core::PhoenixError::Invalid(message))
                if message.starts_with("version_conflict") && attempt == 0 =>
            {
                continue
            }
            Err(error) => return Err(map_error(error)),
        }
    }
    match updated {
        Some(record) => Ok(record),
        None => Err(conflict(format!(
            "meta compiler project `{project_id}` changed concurrently; retry"
        ))),
    }
}

async fn meta_benchmark(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let revision = match body.get("revision").and_then(Value::as_i64) {
        Some(revision) => revision,
        None => return bad("`revision` is required"),
    };
    let score = match body.get("score").and_then(Value::as_f64) {
        Some(score) => score,
        None => return bad("`score` is required"),
    };
    let record = match load_or_init(
        &ledger,
        META,
        &project_id,
        "uncompiled",
        meta_initial(&project_id),
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    if !meta_has_revision(&record, revision) {
        return bad(format!("revision {revision} has not been compiled"));
    }
    let updated = match update_meta_record_with_retry(
        &ledger,
        &project_id,
        |current| {
            if meta_has_revision(current, revision) {
                Ok(())
            } else {
                Err(bad(format!("revision {revision} has not been compiled")))
            }
        },
        "meta_benchmarked",
        json!({"revision": revision, "score": score}),
        |body| {
            let detail = body.get("detail").cloned().unwrap_or(Value::Null);
            push(
                body,
                "benchmarks",
                json!({
                    "revision": revision,
                    "score": score,
                    "detail": detail,
                    "at": crate::routes::iso_now(),
                }),
            );
        },
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    ok(record_json(&updated))
}

async fn meta_hotswap(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let revision = match body.get("revision").and_then(Value::as_i64) {
        Some(revision) => revision,
        None => return bad("`revision` is required"),
    };
    let record = match load_or_init(
        &ledger,
        META,
        &project_id,
        "uncompiled",
        meta_initial(&project_id),
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    if !meta_has_benchmark(&record, revision) {
        return conflict("hotswap requires a benchmark for the target revision");
    }
    let updated = match update_meta_record_with_retry(
        &ledger,
        &project_id,
        |current| {
            if !meta_has_revision(current, revision) {
                return Err(bad(format!("revision {revision} has not been compiled")));
            }
            if !meta_has_benchmark(current, revision) {
                return Err(conflict(
                    "hotswap requires a benchmark for the target revision",
                ));
            }
            Ok(())
        },
        "meta_hotswapped",
        json!({"revision": revision}),
        |body| {
            body["active_revision"] = json!(revision);
            push(
                body,
                "hotswaps",
                json!({"revision": revision, "at": crate::routes::iso_now()}),
            );
        },
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    ok(record_json(&updated))
}

async fn meta_rollback(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let target = match body.get("to_revision").and_then(Value::as_i64) {
        Some(target) => target,
        None => return bad("`to_revision` is required"),
    };
    let record = match load_or_init(
        &ledger,
        META,
        &project_id,
        "uncompiled",
        meta_initial(&project_id),
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    if !meta_has_revision(&record, target) {
        return bad(format!("revision {target} has never been compiled"));
    }
    let updated = match update_meta_record_with_retry(
        &ledger,
        &project_id,
        |current| {
            if meta_has_revision(current, target) {
                Ok(())
            } else {
                Err(bad(format!("revision {target} has never been compiled")))
            }
        },
        "meta_rolled_back",
        json!({"revision": target}),
        |body| {
            body["active_revision"] = json!(target);
            push(
                body,
                "hotswaps",
                json!({
                    "revision": target,
                    "rollback": true,
                    "at": crate::routes::iso_now(),
                }),
            );
        },
    )
    .await
    {
        Ok(record) => record,
        Err(response) => return response,
    };
    ok(record_json(&updated))
}
fn self_config_initial(project_id: &str) -> Value {
    json!({
        "project_id": project_id,
        "profile": {},
        "inferences": [],
        "tunings": [],
        "tune_version": 0,
    })
}

async fn self_config_status(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let record = match load_existing(&ledger, SELF_CONFIG, &project_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    ok(self_config_status_body(&project_id, record.as_ref()))
}

fn self_config_status_body(project_id: &str, record: Option<&LedgerRecord>) -> Value {
    let Some(record) = record else {
        return json!({
            "project_id": project_id,
            "state": "observed",
            "version": 0,
            "profile": {},
            "tune_version": 0,
            "inferences": 0,
            "tunings": 0,
        });
    };
    json!({
        "project_id": project_id,
        "state": record.state,
        "version": record.version,
        "profile": record.body.get("profile").cloned().unwrap_or_else(|| json!({})),
        "tune_version": record.body.get("tune_version").cloned().unwrap_or(json!(0)),
        "inferences": entries(record, "inferences").len(),
        "tunings": entries(record, "tunings").len(),
    })
}

async fn self_config_infer(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let observation = match required_str(&body, "observation") {
        Ok(observation) => observation,
        Err(response) => return response,
    };
    let proposal = body.get("proposal").cloned().unwrap_or_else(|| json!({}));
    if !proposal.is_object() {
        return bad("`proposal` must be an object of profile keys");
    }
    let inference_id = new_id("infer");
    if let Err(response) = load_or_init(
        &ledger,
        SELF_CONFIG,
        &project_id,
        "observed",
        self_config_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let updated = match mutate_and_journal(
        &ledger,
        SELF_CONFIG,
        &project_id,
        None,
        None,
        "self_config_inference",
        |_value| json!({"inference_id": inference_id}),
        |value| {
            push(
                value,
                "inferences",
                json!({
                    "id": inference_id,
                    "observation": observation,
                    "proposal": proposal,
                    "state": "proposed",
                    "at": crate::routes::iso_now(),
                }),
            );
            Ok(())
        },
    )
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let mut value = record_json(&updated);
    value["inference_id"] = json!(inference_id);
    ok(value)
}

async fn self_config_tune(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let key = match required_str(&body, "key") {
        Ok(key) => key,
        Err(response) => return response,
    };
    let value_json = body.get("value").cloned().unwrap_or(Value::Null);
    if value_json.is_null() {
        return bad("`value` is required");
    }
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Err(response) = load_or_init(
        &ledger,
        SELF_CONFIG,
        &project_id,
        "observed",
        self_config_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let applied_version = std::sync::Mutex::new(0i64);
    let updated = match mutate_and_journal(
        &ledger,
        SELF_CONFIG,
        &project_id,
        Some("tuned"),
        None,
        "self_config_tuned",
        |_value| json!({"key": key, "version": *applied_version.lock().expect("applied_version")}),
        |current| {
            *applied_version.lock().expect("applied_version") = current
                .get("tune_version")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                + 1;
            current["tune_version"] = json!(*applied_version.lock().expect("applied_version"));
            if !current
                .get("profile")
                .map(Value::is_object)
                .unwrap_or(false)
            {
                current["profile"] = json!({});
            }
            current["profile"][&key] = value_json.clone();
            push(
                current,
                "tunings",
                json!({
                    "version": applied_version,
                    "key": key,
                    "value": value_json,
                    "reason": reason,
                    "at": crate::routes::iso_now(),
                }),
            );
            Ok(())
        },
    )
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let mut value = record_json(&updated);
    value["tune_version"] = json!(applied_version);
    ok(value)
}

fn rsi_initial(project_id: &str) -> Value {
    json!({"project_id": project_id, "cycles": [], "next_step": 1})
}

async fn rsi_cycle(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    crate::routes::require_ledger!(ledger, &state, &principal);
    let signal = body
        .get("signal")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let metric = body.get("metric").and_then(Value::as_f64);
    if let Err(response) =
        load_or_init(&ledger, RSI, &project_id, "idle", rsi_initial(&project_id)).await
    {
        return response;
    }
    let step = std::sync::Mutex::new(0i64);
    let updated = match mutate_and_journal(
        &ledger,
        RSI,
        &project_id,
        None,
        None,
        "rsi_cycle",
        |_value| json!({"step": *step.lock().expect("step"), "metric": metric}),
        |value| {
            *step.lock().expect("step") =
                value.get("next_step").and_then(Value::as_i64).unwrap_or(1);
            value["next_step"] = json!(*step.lock().expect("step") + 1);
            push(
                value,
                "cycles",
                json!({
                    "step": *step.lock().expect("step"),
                    "signal": signal,
                    "metric": metric,
                    "state": "recorded",
                    "at": crate::routes::iso_now(),
                }),
            );
            Ok(())
        },
    )
    .await
    {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let mut value = record_json(&updated);
    value["step"] = json!(step);
    ok(value)
}

fn avo_initial(project_id: &str) -> Value {
    json!({
        "project_id": project_id,
        "iterations": [],
        "versions": [],
        "attempts": [],
        "next_iteration": 1,
        "head_id": Value::Null,
        "best_score": Value::Null,
    })
}

async fn avo_iterate(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let hypothesis = match body.get("hypothesis").and_then(Value::as_str) {
        Some(value) if value.chars().count() <= 500 => value.to_owned(),
        Some(_) => return bad("`hypothesis` must be at most 500 characters"),
        None => return bad("`hypothesis` is required and must be a string"),
    };
    let modification = match body.get("modification").and_then(Value::as_str) {
        Some(value) if value.chars().count() <= 500 => value.to_owned(),
        Some(_) => return bad("`modification` must be at most 500 characters"),
        None => return bad("`modification` is required and must be a string"),
    };
    let correctness = match body.get("correctness").and_then(Value::as_bool) {
        Some(value) => value,
        None => return bad("`correctness` is required and must be a boolean"),
    };
    let performance_score = match body.get("performance_score").and_then(Value::as_f64) {
        Some(value) if (0.0..=1.0).contains(&value) => value,
        Some(_) => return bad("`performance_score` must be between 0 and 1"),
        None => return bad("`performance_score` is required and must be numeric"),
    };
    let quality_score = match body.get("quality_score").and_then(Value::as_f64) {
        Some(value) if (0.0..=1.0).contains(&value) => value,
        Some(_) => return bad("`quality_score` must be between 0 and 1"),
        None => return bad("`quality_score` is required and must be numeric"),
    };
    let parent_id = match body.get("parent_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) if !value.trim().is_empty() && value.len() <= 200 => {
            Some(value.trim().to_owned())
        }
        Some(Value::String(_)) => {
            return bad("`parent_id` must be a non-empty string of at most 200 bytes")
        }
        Some(_) => return bad("`parent_id` must be a string when supplied"),
    };
    if let Err(response) =
        load_or_init(&ledger, AVO, &project_id, "idle", avo_initial(&project_id)).await
    {
        return response;
    }
    let iteration = std::sync::Mutex::new(0i64);
    let version_id = new_id("v");
    let composite_score = std::sync::Mutex::new(if correctness {
        ((0.5 + 0.3 * performance_score + 0.2 * quality_score) * 10_000.0).round() / 10_000.0
    } else {
        0.0
    });
    let committed = std::sync::Mutex::new(false);
    let updated = match mutate_and_journal(
        &ledger,
        AVO,
        &project_id,
        None,
        None,
        "avo_iteration",
        |_value| json!({"iteration": *iteration.lock().expect("iteration"), "version_id": version_id, "committed": *committed.lock().expect("committed"), "composite_score": *composite_score.lock().expect("composite_score")}),
        |value| {
        *iteration.lock().expect("iteration") = value.get("next_iteration").and_then(Value::as_i64).unwrap_or(1);
        value["next_iteration"] = json!(*iteration.lock().expect("iteration") + 1);
        let best = value.get("best_score").and_then(Value::as_f64);
        *committed.lock().expect("committed") = correctness && best.is_none_or(|best| *composite_score.lock().expect("composite_score") + 1e-12 >= best);
        if !correctness { *composite_score.lock().expect("composite_score") = 0.0; }
        let candidate = json!({
            "version_id": version_id,
            "parent_id": parent_id,
            "hypothesis": hypothesis,
            "modification": modification,
            "correctness": correctness,
            "performance_score": performance_score,
            "quality_score": quality_score,
            "composite_score": *composite_score.lock().expect("composite_score"),
            "created_at": crate::routes::iso_now(),
            "committed": *committed.lock().expect("committed"),
            "rejection_reason": if !correctness { json!("correctness_failure") } else if !*committed.lock().expect("committed") { json!("score_regression") } else { Value::Null },
        });
        push(value, "attempts", candidate.clone());
        push(value, "iterations", json!({"iteration": *iteration.lock().expect("iteration"), "candidate": candidate, "at": crate::routes::iso_now()}));
        if *committed.lock().expect("committed") {
            push(value, "versions", candidate);
            let current_head = value.get("head_id").and_then(Value::as_str).map(str::to_owned);
            if current_head.is_none() || best.is_none_or(|best| *composite_score.lock().expect("composite_score") > best) {
                value["head_id"] = json!(version_id);
            }
            let best_score = best.map_or_else(|| *composite_score.lock().expect("composite_score"), |best| best.max(*composite_score.lock().expect("composite_score")));
            value["best_score"] = json!(best_score);
        }
        Ok(())
    }).await {
        Ok(updated) => updated,
        Err(response) => return response,
    };
    let mut value = record_json(&updated);
    let versions = entries(&updated, "versions");
    let pareto_frontier_size = versions
        .iter()
        .filter(|candidate| {
            let candidate_performance = candidate
                .get("performance_score")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let candidate_quality = candidate
                .get("quality_score")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            !versions.iter().any(|other| {
                let other_performance = other
                    .get("performance_score")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let other_quality = other
                    .get("quality_score")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                other_performance >= candidate_performance
                    && other_quality >= candidate_quality
                    && (other_performance > candidate_performance
                        || other_quality > candidate_quality)
            })
        })
        .count();
    value["iteration"] = json!(iteration);
    value["version_id"] = json!(version_id);
    value["committed"] = json!(committed);
    value["composite_score"] = json!(composite_score);
    value["current_head"] = updated.body.get("head_id").cloned().unwrap_or(Value::Null);
    value["stagnation_detected"] = json!(false);
    value["diagnostic"] = json!({"status": "not_run", "reason": "Phoenix has no AVO supervisor wired to this endpoint"});
    value["active_directive"] = Value::Null;
    value["pareto_frontier_size"] = json!(pareto_frontier_size);
    value["improved"] = json!(committed);
    value["evaluation_executor_available"] = json!(false);
    value["evaluation_note"] = json!("Scores and correctness are caller-supplied measurements; Phoenix applied the recorded commit gate but did not execute candidate evaluation.");
    ok(value)
}
async fn rsi_status(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let record = match load_existing(&ledger, RSI, &project_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    ok(rsi_status_body(&project_id, record.as_ref()))
}

fn rsi_status_body(project_id: &str, record: Option<&LedgerRecord>) -> Value {
    let Some(record) = record else {
        return json!({
            "project_id": project_id,
            "state": "idle",
            "cycles": 0,
            "next_step": 1,
            "latest": Value::Null,
            "best_metric": Value::Null,
        });
    };
    let cycles = entries(record, "cycles");
    let latest = cycles.last().cloned().unwrap_or(Value::Null);
    let best = cycles
        .iter()
        .filter_map(|cycle| cycle.get("metric").and_then(Value::as_f64))
        .fold(None::<f64>, |best, metric| match best {
            Some(best) if best >= metric => Some(best),
            _ => Some(metric),
        });
    json!({
        "project_id": project_id,
        "state": record.state,
        "cycles": cycles.len(),
        "next_step": record.body.get("next_step").cloned().unwrap_or(json!(1)),
        "latest": latest,
        "best_metric": best,
    })
}

async fn avo_lineage(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let record = match load_existing(&ledger, AVO, &project_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    ok(avo_lineage_body(&project_id, record.as_ref()))
}

fn avo_lineage_body(project_id: &str, record: Option<&LedgerRecord>) -> Value {
    let Some(record) = record else {
        return json!({
            "project_id": project_id,
            "head_id": Value::Null,
            "versions": [],
            "pareto_frontier": [],
            "supervisor_status": {"state": "not_configured", "available": false},
            "iterations": [],
            "count": 0,
            "improving": 0,
            "best_score": Value::Null,
        });
    };
    let iterations = entries(record, "iterations");
    let versions = entries(record, "versions");
    let pareto_frontier: Vec<Value> = versions
        .iter()
        .filter(|candidate| {
            let performance = candidate
                .get("performance_score")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let quality = candidate
                .get("quality_score")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            !versions.iter().any(|other| {
                let other_performance = other
                    .get("performance_score")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let other_quality = other
                    .get("quality_score")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                other_performance >= performance
                    && other_quality >= quality
                    && (other_performance > performance || other_quality > quality)
            })
        })
        .cloned()
        .collect();
    let improving = iterations
        .iter()
        .filter(|iteration| {
            iteration
                .get("candidate")
                .and_then(|candidate| candidate.get("committed"))
                .and_then(Value::as_bool)
                == Some(true)
                || iteration.get("improved").and_then(Value::as_bool) == Some(true)
        })
        .count();
    json!({
        "project_id": project_id,
        "head_id": record.body.get("head_id").cloned().unwrap_or(Value::Null),
        "versions": versions,
        "pareto_frontier": pareto_frontier,
        "supervisor_status": {"state": "not_configured", "available": false},
        "iterations": iterations,
        "count": iterations.len(),
        "improving": improving,
        "best_score": record.body.get("best_score").cloned().unwrap_or(Value::Null),
    })
}

async fn add_perpetual_goal(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = crate::routes::projects::resolve(&state, &principal, &project_id).await {
        return response;
    }
    crate::routes::require_ledger!(ledger, &state, &principal);
    let title = match body.get("title").and_then(Value::as_str) {
        Some(title) if (3..=300).contains(&title.trim().chars().count()) => title.trim().to_owned(),
        Some(_) => return bad("title must contain 3 to 300 characters"),
        None => return bad("`title` is required and must be a string"),
    };
    let description = match body.get("description") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(description)) if description.chars().count() <= 2000 => {
            description.clone()
        }
        Some(Value::String(_)) => return bad("description must be at most 2000 characters"),
        Some(_) => return bad("description must be a string"),
    };
    let priority = match body.get("priority") {
        None => 1,
        Some(value) => match value
            .as_u64()
            .filter(|priority| (1..=10).contains(priority))
        {
            Some(priority) => priority as u8,
            None => return bad("priority must be an integer from 1 through 10"),
        },
    };
    if let Err(response) = load_or_init(
        &ledger,
        PERPETUAL,
        &project_id,
        "stopped",
        perpetual_initial(&project_id),
    )
    .await
    {
        return response;
    }
    let goal_id = new_id("goal");
    let now = crate::routes::iso_now();
    let goal = json!({
        "goal_id": goal_id,
        "title": title,
        "description": description,
        "priority": priority,
        "status": "active",
        "progress_percent": 0.0,
        "subtasks": [],
        "created_at": now,
        "updated_at": now,
    });
    let mut current = match load(&ledger, PERPETUAL, &project_id).await {
        Ok(record) => record,
        Err(response) => return response,
    };
    for attempt in 0..2 {
        let mut updated_body = current.body.clone();
        push(&mut updated_body, "goals", goal.clone());
        updated_body["active_goal_id"] = json!(goal_id);
        match ledger
            .put_and_append_event(
                PERPETUAL,
                &project_id,
                &current.state,
                updated_body,
                Some(current.version),
                "perpetual_goal_added",
                json!({"goal_id": goal_id, "priority": priority}),
            )
            .await
        {
            Ok((_record, _event)) => return created(goal),
            Err(phoenix_core::PhoenixError::Invalid(message))
                if message.starts_with("version_conflict") && attempt == 0 =>
            {
                current = match ledger.get(PERPETUAL, &project_id).await {
                    Ok(Some(record)) => record,
                    Ok(None) => return not_found(format!("perpetual project `{project_id}`")),
                    Err(error) => return map_error(error),
                };
            }
            Err(error) => return map_error(error),
        }
    }
    conflict(format!(
        "perpetual goals for `{project_id}` changed concurrently; retry"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::test_support::ReadOnlyLedger;
    use async_trait::async_trait;
    use phoenix_core::PhoenixError;
    use phoenix_storage_surrealdb::capability_ledger::LedgerEvent;
    use serde_json::json;
    use std::sync::{Arc, Mutex, MutexGuard};

    #[derive(Clone)]
    struct MetaWriteLedger {
        state: Arc<Mutex<MetaWriteState>>,
    }

    #[derive(Clone)]
    struct MetaWriteState {
        record: Option<LedgerRecord>,
        version_conflicts_remaining: usize,
        put_calls: usize,
        events: Vec<LedgerEvent>,
    }

    impl MetaWriteLedger {
        fn new(record: LedgerRecord, version_conflicts_remaining: usize) -> Self {
            Self {
                state: Arc::new(Mutex::new(MetaWriteState {
                    record: Some(record),
                    version_conflicts_remaining,
                    put_calls: 0,
                    events: Vec::new(),
                })),
            }
        }

        fn lock_state(&self) -> phoenix_core::Result<MutexGuard<'_, MetaWriteState>> {
            self.state.lock().map_err(|_| {
                PhoenixError::Unavailable("test ledger state lock was poisoned".into())
            })
        }

        fn snapshot(&self) -> phoenix_core::Result<MetaWriteState> {
            self.lock_state().map(|state| state.clone())
        }
    }

    #[async_trait]
    impl CapabilityLedger for MetaWriteLedger {
        fn scoped_to(&self, _owner_id: &str) -> Arc<dyn CapabilityLedger> {
            Arc::new(self.clone())
        }

        async fn put(
            &self,
            _collection: &str,
            record_id: &str,
            state_name: &str,
            body: Value,
            expected_version: Option<u64>,
        ) -> phoenix_core::Result<LedgerRecord> {
            let mut state = self.lock_state()?;
            state.put_calls += 1;
            if state.version_conflicts_remaining > 0 {
                state.version_conflicts_remaining -= 1;
                return Err(PhoenixError::Invalid("version_conflict: test retry".into()));
            }

            let Some(record) = state.record.as_mut() else {
                return Err(PhoenixError::NotFound {
                    entity: "capability record",
                    id: record_id.to_owned(),
                });
            };
            if expected_version != Some(record.version) {
                return Err(PhoenixError::Invalid(
                    "version_conflict: stale test version".into(),
                ));
            }

            record.version = record.version.saturating_add(1);
            record.state = state_name.to_owned();
            record.body = body;
            Ok(record.clone())
        }

        async fn get(
            &self,
            _collection: &str,
            _record_id: &str,
        ) -> phoenix_core::Result<Option<LedgerRecord>> {
            self.lock_state().map(|state| state.record.clone())
        }

        async fn list(
            &self,
            _collection: &str,
            _state: Option<&str>,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<LedgerRecord>> {
            Ok(Vec::new())
        }

        async fn delete(&self, _collection: &str, _record_id: &str) -> phoenix_core::Result<bool> {
            Ok(false)
        }

        async fn append_event(
            &self,
            collection: &str,
            record_id: &str,
            kind: &str,
            body: Value,
        ) -> phoenix_core::Result<LedgerEvent> {
            let mut state = self.lock_state()?;
            let seq = u64::try_from(state.events.len() + 1)
                .map_err(|_| PhoenixError::Unavailable("test event sequence overflowed".into()))?;
            let event = LedgerEvent {
                event_id: format!("test-event-{seq}"),
                collection: collection.to_owned(),
                record_id: record_id.to_owned(),
                seq,
                kind: kind.to_owned(),
                body,
                at: "2026-01-01T00:00:00Z".to_owned(),
            };
            state.events.push(event.clone());
            Ok(event)
        }

        async fn events(
            &self,
            _collection: &str,
            _record_id: &str,
            _after_seq: u64,
            _limit: usize,
        ) -> phoenix_core::Result<Vec<LedgerEvent>> {
            self.lock_state().map(|state| state.events.clone())
        }
    }

    #[test]
    fn optional_manual_note_accepts_missing_and_null_but_rejects_invalid_values() {
        assert_eq!(parse_manual_note(&json!({})), Ok(None));
        assert_eq!(parse_manual_note(&json!({ "note": null })), Ok(None));
        assert_eq!(
            parse_manual_note(&json!({ "note": "  investigate  " })),
            Ok(Some("investigate".to_string()))
        );
        assert_eq!(
            parse_manual_note(&json!({ "note": "  " })),
            Err("`note` must not be empty when supplied")
        );
        assert_eq!(
            parse_manual_note(&json!({ "note": 7 })),
            Err("`note` must be a string when supplied")
        );
    }

    fn stored(collection: &str, state: &str, body: Value) -> LedgerRecord {
        LedgerRecord {
            collection: collection.to_owned(),
            record_id: "p1".to_owned(),
            owner_id: "owner".to_owned(),
            state: state.to_owned(),
            version: 3,
            body,
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            updated_at: "2026-01-02T00:00:00Z".to_owned(),
        }
    }

    #[tokio::test]
    async fn a_status_read_never_creates_the_record_it_reports() {
        let ledger: Arc<dyn CapabilityLedger> = Arc::new(ReadOnlyLedger::default());
        let record = load_existing(&ledger, RSI, "p1").await.unwrap();
        assert!(record.is_none());
    }

    #[test]
    fn a_missing_rsi_record_reads_as_idle() {
        let body = rsi_status_body("p1", None);
        assert_eq!(body["project_id"], "p1");
        assert_eq!(body["state"], "idle");
        assert_eq!(body["cycles"], json!(0));
        assert_eq!(body["next_step"], json!(1));
        assert!(body["latest"].is_null());
        assert!(body["best_metric"].is_null());
    }

    #[test]
    fn a_stored_rsi_record_still_reports_its_cycles() {
        let record = stored(
            RSI,
            "idle",
            json!({
                "cycles": [
                    {"step": 1, "metric": 0.5},
                    {"step": 2, "metric": 0.9},
                    {"step": 3, "metric": 0.7},
                ],
                "next_step": 4,
            }),
        );
        let body = rsi_status_body("p1", Some(&record));
        assert_eq!(body["cycles"], json!(3));
        assert_eq!(body["next_step"], json!(4));
        assert_eq!(body["best_metric"], json!(0.9));
        assert_eq!(body["latest"]["step"], json!(3));
    }

    #[test]
    fn a_missing_avo_record_reads_as_an_empty_lineage() {
        let body = avo_lineage_body("p1", None);
        assert_eq!(body["count"], json!(0));
        assert_eq!(body["versions"], json!([]));
        assert_eq!(body["pareto_frontier"], json!([]));
        assert!(body["head_id"].is_null());
        assert_eq!(body["supervisor_status"]["available"], false);
    }

    #[test]
    fn a_missing_self_config_record_reads_as_observed() {
        let body = self_config_status_body("p1", None);
        assert_eq!(body["state"], "observed");
        assert_eq!(body["version"], json!(0));
        assert_eq!(body["profile"], json!({}));
        assert_eq!(body["inferences"], json!(0));
        assert_eq!(body["tunings"], json!(0));
    }

    #[test]
    fn a_missing_meta_record_reads_as_an_empty_lineage() {
        let body = meta_lineage_body("p1", None);
        assert!(body["active_revision"].is_null());
        assert_eq!(body["revisions"], json!([]));
        assert_eq!(body["benchmarks"], json!([]));
        assert_eq!(body["hotswaps"], json!([]));
    }

    #[test]
    fn a_stored_meta_record_still_reports_its_revisions() {
        let record = stored(
            META,
            "compiled",
            json!({"active_revision": 2, "revisions": [{"revision": 1}, {"revision": 2}]}),
        );
        let body = meta_lineage_body("p1", Some(&record));
        assert_eq!(body["active_revision"], json!(2));
        assert_eq!(body["revisions"].as_array().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn meta_rollback_update_retries_once_and_appends_one_event() {
        let fake = MetaWriteLedger::new(
            stored(
                META,
                "compiled",
                json!({"active_revision": 3, "revisions": [{"revision": 2}]}),
            ),
            1,
        );
        let ledger: Arc<dyn CapabilityLedger> = Arc::new(fake.clone());

        let update = update_meta_record_with_retry(
            &ledger,
            "p1",
            |current| {
                if meta_has_revision(current, 2) {
                    Ok(())
                } else {
                    Err(bad("revision 2 has never been compiled"))
                }
            },
            "meta_rolled_back",
            json!({"revision": 2}),
            |body| {
                body["active_revision"] = json!(2);
                push(
                    body,
                    "hotswaps",
                    json!({"revision": 2, "rollback": true, "at": "test"}),
                );
            },
        )
        .await;

        assert!(update.is_ok());
        let updated = match update {
            Ok(record) => record,
            Err(_) => return,
        };
        assert_eq!(updated.body["active_revision"], json!(2));
        let rollback = updated
            .body
            .get("hotswaps")
            .and_then(Value::as_array)
            .and_then(|hotswaps| hotswaps.first())
            .and_then(|entry| entry.get("rollback"))
            .and_then(Value::as_bool);
        assert_eq!(rollback, Some(true));

        let snapshot = fake.snapshot();
        assert!(snapshot.is_ok());
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            Err(_) => return,
        };
        assert_eq!(snapshot.put_calls, 2);
        assert_eq!(snapshot.events.len(), 1);
        let event = snapshot.events.first();
        assert!(event.is_some());
        if let Some(event) = event {
            assert_eq!(event.kind, "meta_rolled_back");
            assert_eq!(event.body, json!({"revision": 2}));
        }
    }

    #[tokio::test]
    async fn meta_update_stops_after_a_second_version_conflict() {
        let fake = MetaWriteLedger::new(
            stored(META, "compiled", json!({"revisions": [{"revision": 2}]})),
            2,
        );
        let ledger: Arc<dyn CapabilityLedger> = Arc::new(fake.clone());

        let update = update_meta_record_with_retry(
            &ledger,
            "p1",
            |_| Ok(()),
            "meta_rolled_back",
            json!({"revision": 2}),
            |_| {},
        )
        .await;

        assert!(update.is_err());
        let response = match update {
            Err(response) => response,
            Ok(_) => return,
        };
        assert_eq!(response.status(), axum::http::StatusCode::CONFLICT);

        let snapshot = fake.snapshot();
        assert!(snapshot.is_ok());
        let snapshot = match snapshot {
            Ok(snapshot) => snapshot,
            Err(_) => return,
        };
        assert_eq!(snapshot.put_calls, 2);
        assert!(snapshot.events.is_empty());
    }
}
