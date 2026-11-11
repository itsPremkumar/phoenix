//! Durable Enterprise mission planning and sprint execution.
//!
//! Planning records, DAGs, task dispatch claims, and run links live in the
//! owner-scoped SurrealDB capability ledger. A sprint step starts real Phoenix
//! runs; it never marks a task complete just because it was selected for work.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_core::{RunId, ThreadId};
use phoenix_security::identity::{Action, Permission, Principal, Resource, Role};
use phoenix_storage_surrealdb::capability_ledger::CapabilityLedger;
use phoenix_storage_surrealdb::{ConversationRepository, RunRepository};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Digest;

use crate::AppState;

const MISSIONS: &str = "enterprise_mission";
const EPICS: &str = "enterprise_epic";
const SPECS: &str = "enterprise_spec";
const SPRINTS: &str = "enterprise_sprint";
const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_ACTIVE_TASK_RUNS: usize = 2;

#[derive(Debug, Deserialize)]
struct DecomposeMissionRequest {
    mission_id: String,
    objective: String,
}

#[derive(Debug, Deserialize)]
struct CompileSprintRequest {
    spec_id: String,
}

#[derive(Debug, Deserialize)]
struct VerifySprintTaskRequest {
    passed: bool,
    evidence: String,
}

fn read_permission(state: &AppState, principal: &Principal) -> Result<(), Response> {
    crate::routes::browser::require_permission(state, principal, Resource::Workflows, Action::Read)
}

fn admin_permission(state: &AppState, principal: &Principal) -> Result<(), Response> {
    if !state.auth.is_enabled() && !principal.is_authenticated() {
        return Ok(());
    }
    let permission = Permission::new(Resource::Workflows, Action::Admin);
    if principal.has_role(Role::Admin) || state.auth.allows(principal, permission) {
        Ok(())
    } else {
        Err(crate::api_error(
            StatusCode::FORBIDDEN,
            "Enterprise mission and sprint mutations require an administrator",
        ))
    }
}

fn ledger_for(
    state: &AppState,
    principal: &Principal,
) -> Result<std::sync::Arc<dyn CapabilityLedger>, Response> {
    crate::routes::parity::ledger_for(state, principal)
}

async fn persist_event(
    ledger: &std::sync::Arc<dyn CapabilityLedger>,
    collection: &str,
    record_id: &str,
    state: &str,
    body: Value,
    expected_version: Option<u64>,
    event_kind: &str,
    event_body: Value,
) -> Result<phoenix_storage_surrealdb::capability_ledger::LedgerRecord, phoenix_core::PhoenixError>
{
    ledger
        .put_and_append_event(
            collection,
            record_id,
            state,
            body,
            expected_version,
            event_kind,
            event_body,
        )
        .await
        .map(|(record, _)| record)
}

fn now_seconds() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

fn stable_id(prefix: &str, key: &str) -> String {
    let digest = sha2::Sha256::digest(key.as_bytes());
    format!("{prefix}_{}", hex::encode(&digest[..12]))
}

fn record_not_found(kind: &str, id: &str) -> Response {
    crate::routes::parity::not_found(format!("{kind} `{id}`"))
}

fn epic_templates() -> [(&'static str, &'static str, u64); 5] {
    [
        (
            "architecture",
            "Unified System Architecture & Interface Contracts",
            1,
        ),
        (
            "engineering",
            "Core Engine Implementation & Gateway Endpoints",
            1,
        ),
        (
            "security",
            "Security Boundaries & Zero-Trust Verification",
            2,
        ),
        ("performance", "Benchmark Validation & Latency Analysis", 2),
        (
            "documentation",
            "Technical Specifications & Operator Documentation",
            3,
        ),
    ]
}

fn task_definition_of_done(index: usize) -> &'static [&'static str] {
    match index {
        0 => &[
            "Schema validation models defined",
            "Backward compatibility assured",
        ],
        1 => &[
            "Async endpoints mounted",
            "Core backend behavior is integrated",
        ],
        2 => &[
            "Sandbox and authorization boundaries reviewed",
            "Security findings and evidence reported",
        ],
        3 => &[
            "Benchmark execution is real and reproducible",
            "Latency measurements include their evidence basis",
        ],
        4 => &[
            "Frontend API contracts are integrated",
            "Existing user-facing behavior is preserved",
        ],
        _ => &["Documentation updated in catalog", "Operator guide drafted"],
    }
}

/// Read the owner-scoped planning artifacts consumed by Phoenix's War Room.
async fn pipeline(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = read_permission(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let epics = match ledger.list(EPICS, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let sprints = match ledger.list(SPRINTS, None, 500).await {
        Ok(rows) => rows,
        Err(error) => return crate::routes::parity::map_error(error),
    };
    Json(json!({
        "epics": epics.into_iter().map(|row| row.body).collect::<Vec<_>>(),
        "sprints": sprints.into_iter().map(|row| row.body).collect::<Vec<_>>(),
    }))
    .into_response()
}

/// Decompose one strategic objective into durable department epics and specs.
/// Repeating the request for the same mission and objective is idempotent.
async fn decompose_mission(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<DecomposeMissionRequest>,
) -> Response {
    if let Err(response) = admin_permission(&state, &principal) {
        return response;
    }
    let mission_id = input.mission_id.trim();
    let objective = input.objective.trim();
    if mission_id.is_empty()
        || mission_id.len() > 200
        || objective.len() < 5
        || objective.len() > 16_000
    {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "mission_id must be non-empty (max 200 bytes) and objective must be 5 to 16000 bytes",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let now = now_seconds();
    let planned_epic_ids: Vec<String> = epic_templates()
        .iter()
        .map(|(department, _, _)| stable_id("epic", &format!("{mission_id}:{department}")))
        .collect();
    let mission_body = json!({
        "mission_id": mission_id, "title": format!("Mission: {}", objective.chars().take(80).collect::<String>()),
        "objective": objective, "epics": planned_epic_ids, "status": "active", "created_at": now,
    });
    match persist_event(
        &ledger,
        MISSIONS,
        mission_id,
        "active",
        mission_body.clone(),
        Some(0),
        "mission_registered",
        json!({"objective": objective}),
    )
    .await
    {
        Ok(_) => {}
        Err(error) if error.to_string().contains("version_conflict") => {
            let current = match ledger.get(MISSIONS, mission_id).await {
                Ok(Some(row)) => row,
                Ok(None) => return crate::routes::parity::map_error(error),
                Err(read_error) => return crate::routes::parity::map_error(read_error),
            };
            if current.body.get("objective").and_then(Value::as_str) != Some(objective) {
                return crate::api_error(
                    StatusCode::CONFLICT,
                    "mission_id already exists with a different objective",
                );
            }
        }
        Err(error) => return crate::routes::parity::map_error(error),
    }

    let mut epic_rows = Vec::new();
    let mut spec_rows = Vec::new();
    for (department, title, priority) in epic_templates() {
        let epic_id = stable_id("epic", &format!("{mission_id}:{department}"));
        let description = match department {
            "architecture" => format!("Formulate extensible schemas, interfaces, and knowledge models for: {objective}"),
            "engineering" => format!("Implement and integrate the system capabilities required for: {objective}"),
            "security" => format!("Define and verify security boundaries and recovery controls for: {objective}"),
            "performance" => format!("Measure real benchmarks and optimize verified bottlenecks for: {objective}"),
            _ => format!("Document the architecture, API contracts, and operator procedures for: {objective}"),
        };
        let epic = json!({"epic_id": epic_id, "mission_id": mission_id, "title": title, "description": description, "target_department": department, "priority": priority, "status": "open", "created_at": now});
        match persist_event(
            &ledger,
            EPICS,
            &epic_id,
            "open",
            epic.clone(),
            Some(0),
            "epic_created",
            json!({"mission_id": mission_id}),
        )
        .await
        {
            Ok(_) => {}
            Err(error) if error.to_string().contains("version_conflict") => {}
            Err(error) => return crate::routes::parity::map_error(error),
        }
        let spec_id = format!("spec_{epic_id}");
        let spec = json!({
            "spec_id": spec_id, "epic_id": epic_id,
            "title": format!("Technical Spec: {title}"), "architect_bot": "bot-cto",
            "requirements": [description, "Keep execution asynchronous and owner-scoped", "Preserve existing API contracts and data"],
            "acceptance_criteria": ["Malformed requests are rejected with actionable errors", "Changes preserve existing behavior", "Required security boundaries are enforced"],
            "definition_of_done": ["Implementation is integrated with Phoenix services", "Relevant tests and database checks pass", "Operator and recovery documentation is current"],
            "status": "approved", "created_at": now,
        });
        match persist_event(
            &ledger,
            SPECS,
            &spec_id,
            "approved",
            spec.clone(),
            Some(0),
            "spec_created",
            json!({"epic_id": epic_id}),
        )
        .await
        {
            Ok(_) => {}
            Err(error) if error.to_string().contains("version_conflict") => {}
            Err(error) => return crate::routes::parity::map_error(error),
        }
        epic_rows.push(epic);
        spec_rows.push(spec);
    }
    (StatusCode::CREATED, Json(json!({"mission_id": mission_id, "epics": epic_rows, "specs": spec_rows, "journal_warnings": []}))).into_response()
}

/// Compile a specification into a persisted dependency graph ready for real
/// Phoenix runs. No task is marked complete during compilation or selection.
async fn compile_sprint(
    State(state): State<AppState>,
    principal: Principal,
    Json(input): Json<CompileSprintRequest>,
) -> Response {
    if let Err(response) = admin_permission(&state, &principal) {
        return response;
    }
    let spec_id = input.spec_id.trim();
    if spec_id.is_empty() || spec_id.len() > 200 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "spec_id must be non-empty and at most 200 bytes",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let spec = match ledger.get(SPECS, spec_id).await {
        Ok(Some(spec)) => spec,
        Ok(None) => return record_not_found("Enterprise technical spec", spec_id),
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let sprint_id = crate::routes::parity::new_id("sprint");
    let task_specs = [
        (
            "Design data schemas and capability contracts",
            "bot-system-architect",
            "architecture",
            Vec::<usize>::new(),
            4_000u64,
        ),
        (
            "Implement core backend and API behavior",
            "bot-backend-swe",
            "engineering",
            vec![0],
            8_000,
        ),
        (
            "Review security and sandbox boundaries",
            "bot-appsec-auditor",
            "security",
            vec![1],
            3_000,
        ),
        (
            "Run and analyze relevant benchmarks",
            "bot-latency-profiler",
            "performance",
            vec![1],
            5_000,
        ),
        (
            "Integrate frontend API contracts",
            "bot-frontend-swe",
            "engineering",
            vec![1],
            6_000,
        ),
        (
            "Update API and operator documentation",
            "bot-api-specifier",
            "documentation",
            vec![2, 3, 4],
            2_500,
        ),
    ];
    let task_ids: Vec<String> = task_specs
        .iter()
        .map(|_| crate::routes::parity::new_id("dagtask"))
        .collect();
    let tasks: Vec<Value> = task_specs.iter().enumerate().map(|(index, (title, assigned_bot, department, dependencies, estimated_tokens))| {
        json!({
            "task_id": task_ids[index], "title": title, "assigned_bot": assigned_bot, "department": department,
            "dependencies": dependencies.iter().map(|dependency| task_ids[*dependency].clone()).collect::<Vec<_>>(),
            "status": "pending", "definition_of_done": task_definition_of_done(index),
            "dod_verified": false, "execution_output": "", "estimated_tokens": estimated_tokens,
            "actual_tokens": 0, "run_id": Value::Null, "thread_id": Value::Null, "dispatch_state": "idle",
        })
    }).collect();
    let topology = vec![
        vec![task_ids[0].clone()],
        vec![task_ids[1].clone()],
        vec![
            task_ids[2].clone(),
            task_ids[3].clone(),
            task_ids[4].clone(),
        ],
        vec![task_ids[5].clone()],
    ];
    let now = now_seconds();
    let spec_context = json!({
        "title": spec.body.get("title").cloned().unwrap_or_else(|| json!("Enterprise work")),
        "requirements": spec.body.get("requirements").cloned().unwrap_or_else(|| json!([])),
        "acceptance_criteria": spec.body.get("acceptance_criteria").cloned().unwrap_or_else(|| json!([])),
        "definition_of_done": spec.body.get("definition_of_done").cloned().unwrap_or_else(|| json!([])),
    });
    let sprint = json!({"sprint_id": sprint_id, "spec_id": spec_id, "title": format!("Sprint: {}", spec.body.get("title").and_then(Value::as_str).unwrap_or("Enterprise work")), "spec_context": spec_context, "tasks": tasks, "topology_layers": topology, "status": "active", "progress_percent": 0.0, "created_at": now, "updated_at": now});
    match persist_event(
        &ledger,
        SPRINTS,
        &sprint_id,
        "active",
        sprint.clone(),
        Some(0),
        "sprint_compiled",
        json!({"spec_id": spec_id, "task_count": task_ids.len()}),
    )
    .await
    {
        Ok(_) => {
            let mut response = sprint;
            response["journal_warning"] = Value::Null;
            (StatusCode::CREATED, Json(response)).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

fn task_index(body: &Value, task_id: &str) -> Option<usize> {
    body.get("tasks")?
        .as_array()?
        .iter()
        .position(|task| task.get("task_id").and_then(Value::as_str) == Some(task_id))
}

fn update_task(body: &mut Value, task_id: &str, update: impl FnOnce(&mut Value)) -> bool {
    let Some(index) = task_index(body, task_id) else {
        return false;
    };
    let Some(task) = body
        .get_mut("tasks")
        .and_then(Value::as_array_mut)
        .and_then(|tasks| tasks.get_mut(index))
    else {
        return false;
    };
    update(task);
    true
}

fn derive_sprint_state(body: &mut Value) {
    let tasks = body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let completed = tasks
        .iter()
        .filter(|task| task.get("status").and_then(Value::as_str) == Some("completed"))
        .count();
    let all_verified = tasks
        .iter()
        .all(|task| task.get("dod_verified").and_then(Value::as_bool) == Some(true));
    let failed = tasks
        .iter()
        .any(|task| task.get("status").and_then(Value::as_str) == Some("failed"));
    let total = tasks.len();
    body["progress_percent"] = json!(if total == 0 {
        0.0
    } else {
        (completed as f64 / total as f64 * 1000.0).round() / 10.0
    });
    body["status"] = json!(if completed == total && all_verified && total > 0 {
        "completed"
    } else if failed {
        "blocked"
    } else {
        "active"
    });
    body["updated_at"] = json!(now_seconds());
}

fn bounded_output(value: &str) -> String {
    const MAX_OUTPUT_BYTES: usize = 32 * 1024;
    if value.len() <= MAX_OUTPUT_BYTES {
        return value.to_owned();
    }
    let mut end = MAX_OUTPUT_BYTES - '…'.len_utf8();
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &value[..end])
}

async fn reconcile_task_runs(
    state: &AppState,
    owner: &str,
    body: &mut Value,
) -> Result<Vec<String>, Response> {
    let Some(repository) = state.run_repository.as_ref() else {
        return Ok(Vec::new());
    };
    let runs = repository.scoped_to(owner);
    let tasks = body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut newly_completed = Vec::new();
    for task in tasks {
        if task.get("status").and_then(Value::as_str) != Some("in_progress") {
            continue;
        }
        let Some(raw_run) = task.get("run_id").and_then(Value::as_str) else {
            continue;
        };
        let run_id = match raw_run.parse::<RunId>() {
            Ok(id) => id,
            Err(_) => continue,
        };
        let run = runs
            .get_run(run_id)
            .await
            .map_err(crate::routes::parity::map_error)?;
        let Some(run) = run else {
            let dispatch_started = task
                .get("dispatch_started_at")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if task.get("dispatch_state").and_then(Value::as_str) == Some("starting")
                && dispatch_started > 0.0
                && now_seconds() - dispatch_started >= 300.0
            {
                let task_id = task
                    .get("task_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                update_task(body, &task_id, |task| {
                    task["status"] = json!("failed");
                    task["dispatch_state"] = json!("recovery_required");
                    task["execution_output"] = json!("No Phoenix run record appeared within five minutes of the dispatch claim. An administrator may retry this task after confirming no external execution occurred.");
                });
            }
            continue;
        };
        if task.get("thread_id").and_then(Value::as_str) != Some(run.thread_id.as_str()) {
            continue;
        }
        let task_id = task
            .get("task_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        match run.state.as_str() {
            "completed" => {
                update_task(body, &task_id, |task| {
                    task["status"] = json!("completed");
                    task["dispatch_state"] = json!("completed");
                    task["execution_output"] =
                        json!(bounded_output(run.output.as_deref().unwrap_or("")));
                    task["actual_tokens"] =
                        json!(run.tokens_in.saturating_add(run.tokens_out).max(0) as u64);
                    // A finished run is not independent evidence that its DoD holds.
                    task["dod_verified"] = json!(false);
                });
                newly_completed.push(task_id);
            }
            "failed" | "cancelled" => {
                update_task(body, &task_id, |task| {
                    task["status"] = json!("failed");
                    task["dispatch_state"] = json!(run.state);
                    task["execution_output"] = json!(bounded_output(
                        run.error
                            .as_deref()
                            .unwrap_or("run stopped without an error detail")
                    ));
                });
            }
            _ => {}
        }
    }
    Ok(newly_completed)
}

/// Advance dependencies, reconcile actual Phoenix run states, and dispatch at
/// most two newly-ready tasks. Admission is claimed in SurrealDB before a run
/// starts so retries cannot launch duplicate work.
async fn step_sprint(
    State(state): State<AppState>,
    principal: Principal,
    Path(sprint_id): Path<String>,
) -> Response {
    if let Err(response) = admin_permission(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let mut record = match ledger.get(SPRINTS, &sprint_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return record_not_found("Enterprise sprint", &sprint_id),
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let owner = crate::memory_owner_for_principal(&principal);
    let mut body = record.body.clone();
    let mut advanced = match reconcile_task_runs(&state, &owner, &mut body).await {
        Ok(ids) => ids,
        Err(response) => return response,
    };
    derive_sprint_state(&mut body);
    if body != record.body {
        record = match persist_event(
            &ledger,
            SPRINTS,
            &sprint_id,
            body.get("status")
                .and_then(Value::as_str)
                .unwrap_or(&record.state),
            body.clone(),
            Some(record.version),
            "sprint_runs_reconciled",
            json!({"task_count": advanced.len()}),
        )
        .await
        {
            Ok(updated) => updated,
            Err(error) => return crate::routes::parity::map_error(error),
        };
    }
    if record.state == "completed" {
        return Json(json!({"sprint_id": sprint_id, "status": "completed", "progress_percent": record.body.get("progress_percent"), "completed_tasks_count": record.body.get("tasks").and_then(Value::as_array).map(|tasks| tasks.iter().filter(|task| task.get("status").and_then(Value::as_str) == Some("completed")).count()).unwrap_or(0), "total_tasks": record.body.get("tasks").and_then(Value::as_array).map(Vec::len).unwrap_or(0), "advanced_tasks": advanced, "running_tasks": []})).into_response();
    }
    let Some(conversation_repository) = state.conversation_repository.as_ref() else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "conversation repository is unavailable; sprint tasks were not dispatched",
        );
    };
    if state.run_repository.is_none() {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "run repository is unavailable; sprint tasks were not dispatched",
        );
    }
    let conversations = conversation_repository.scoped_to(&owner);
    let active_count = record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|task| task.get("status").and_then(Value::as_str) == Some("in_progress"))
        .count();
    let capacity = MAX_ACTIVE_TASK_RUNS.saturating_sub(active_count);
    let tasks = record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let completed_ids: std::collections::BTreeSet<String> = tasks
        .iter()
        .filter(|task| task.get("status").and_then(Value::as_str) == Some("completed"))
        .filter_map(|task| {
            task.get("task_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    let candidates: Vec<Value> = tasks
        .iter()
        .filter(|task| {
            task.get("status").and_then(Value::as_str) == Some("pending")
                && task
                    .get("dependencies")
                    .and_then(Value::as_array)
                    .is_some_and(|deps| {
                        deps.iter()
                            .all(|dep| dep.as_str().is_some_and(|id| completed_ids.contains(id)))
                    })
        })
        .take(capacity)
        .cloned()
        .collect();

    let mut dispatch_errors = Vec::new();
    let mut journal_warnings = Vec::new();
    for task in candidates {
        let task_id = task
            .get("task_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let title = task
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Enterprise task")
            .to_owned();
        let description = task
            .get("definition_of_done")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|value| format!("- {value}"))
            .collect::<Vec<_>>()
            .join("\n");
        let context = record
            .body
            .get("spec_context")
            .cloned()
            .unwrap_or(Value::Null);
        let requirements = context
            .get("requirements")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|value| format!("- {value}"))
            .collect::<Vec<_>>()
            .join("\n");
        let acceptance = context
            .get("acceptance_criteria")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|value| format!("- {value}"))
            .collect::<Vec<_>>()
            .join("\n");
        let prompt = format!("Execute this Enterprise sprint task using the tools and capabilities available to you. Treat the following specification as the parent scope; do not silently broaden it.\n\nSpecification: {}\nRequirements:\n{}\nAcceptance criteria:\n{}\n\nTask: {title}\nRequested specialist: {} (planning metadata only; Phoenix runs this through its configured AgentRunner and does not instantiate a separate bot identity here)\nDepartment: {}\n\nTask definition of done (report evidence honestly; do not claim unperformed checks):\n{}",
            context.get("title").and_then(Value::as_str).unwrap_or("Enterprise work"),
            if requirements.is_empty() { "- No additional specification requirements were recorded." } else { &requirements },
            if acceptance.is_empty() { "- No additional acceptance criteria were recorded." } else { &acceptance },
            task.get("assigned_bot").and_then(Value::as_str).unwrap_or("general agent"),
            task.get("department").and_then(Value::as_str).unwrap_or("general"),
            description);
        if prompt.len() > MAX_INPUT_BYTES {
            dispatch_errors.push(
                json!({"task_id": task_id, "error": "task prompt exceeds Phoenix run input limit"}),
            );
            continue;
        }
        let task_thread = ThreadId::new();
        let run_id = RunId::new();
        let mut claimed_body = record.body.clone();
        update_task(&mut claimed_body, &task_id, |item| {
            item["status"] = json!("in_progress");
            item["dispatch_state"] = json!("starting");
            item["run_id"] = json!(run_id.to_string());
            item["thread_id"] = json!(task_thread.to_string());
            item["dispatch_started_at"] = json!(now_seconds());
        });
        derive_sprint_state(&mut claimed_body);
        record = match persist_event(&ledger, SPRINTS, &sprint_id, "active", claimed_body, Some(record.version), "sprint_task_claimed", json!({"task_id": task_id, "run_id": run_id.to_string(), "thread_id": task_thread.to_string()})).await {
            Ok(updated) => updated,
            Err(error) => return crate::routes::parity::map_error(error),
        };
        if let Err(error) = conversations
            .create_thread(task_thread.clone(), Some(&title), None)
            .await
        {
            let mut failed_body = record.body.clone();
            update_task(&mut failed_body, &task_id, |item| {
                item["status"] = json!("failed");
                item["dispatch_state"] = json!("failed");
                item["execution_output"] = json!(error.public_message());
            });
            derive_sprint_state(&mut failed_body);
            // Read the status into an owned value first: borrowing `failed_body` for the
            // status and moving it in the same call is what the borrow checker refused.
            let failed_status = failed_body
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("blocked")
                .to_owned();
            record = match persist_event(
                &ledger,
                SPRINTS,
                &sprint_id,
                &failed_status,
                failed_body,
                Some(record.version),
                "sprint_task_start_failed",
                json!({"task_id": task_id, "reason": error.public_message()}),
            )
            .await
            {
                Ok(updated) => updated,
                Err(write_error) => return crate::routes::parity::map_error(write_error),
            };
            dispatch_errors.push(json!({"task_id": task_id, "error": error.public_message()}));
            continue;
        }
        match state
            .agent
            .clone()
            .with_memory_owner(&owner)
            .start_api_run(run_id.clone(), task_thread.clone(), prompt, None)
            .await
        {
            Ok(_) => {
                let mut updated_body = record.body.clone();
                update_task(&mut updated_body, &task_id, |item| {
                    item["dispatch_state"] = json!("running")
                });
                derive_sprint_state(&mut updated_body);
                record = match persist_event(&ledger, SPRINTS, &sprint_id, "active", updated_body, Some(record.version), "sprint_task_dispatched", json!({"task_id": task_id, "run_id": run_id.to_string(), "thread_id": task_thread.to_string()})).await {
                    Ok(updated) => updated, Err(error) => return crate::routes::parity::map_error(error),
                };
                advanced.push(task_id.clone());
            }
            Err(error) => {
                let mut failed_body = record.body.clone();
                update_task(&mut failed_body, &task_id, |item| {
                    item["status"] = json!("failed");
                    item["dispatch_state"] = json!("failed");
                    item["execution_output"] = json!(bounded_output(&error.public_message()));
                });
                derive_sprint_state(&mut failed_body);
                let failed_status = failed_body
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("blocked")
                    .to_owned();
                record = match persist_event(
                    &ledger,
                    SPRINTS,
                    &sprint_id,
                    &failed_status,
                    failed_body,
                    Some(record.version),
                    "sprint_task_start_failed",
                    json!({"task_id": task_id, "reason": error.public_message()}),
                )
                .await
                {
                    Ok(updated) => updated,
                    Err(write_error) => return crate::routes::parity::map_error(write_error),
                };
                dispatch_errors.push(json!({"task_id": task_id, "error": error.public_message()}));
            }
        }
    }
    let tasks = record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let total = tasks.len();
    let completed = tasks
        .iter()
        .filter(|task| task.get("status").and_then(Value::as_str) == Some("completed"))
        .count();
    let running: Vec<String> = tasks
        .iter()
        .filter(|task| task.get("status").and_then(Value::as_str) == Some("in_progress"))
        .filter_map(|task| {
            task.get("task_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    if ledger
        .append_event(
            SPRINTS,
            &sprint_id,
            "sprint_step_requested",
            json!({"advanced_tasks": advanced, "errors": dispatch_errors.len()}),
        )
        .await
        .is_err()
    {
        journal_warnings.push("sprint_step_requested".to_owned());
    }
    Json(json!({
        "sprint_id": sprint_id, "status": record.state,
        "progress_percent": record.body.get("progress_percent").and_then(Value::as_f64).unwrap_or(0.0),
        "completed_tasks_count": completed, "total_tasks": total,
        "advanced_tasks": advanced, "running_tasks": running,
        "errors": dispatch_errors, "journal_warnings": journal_warnings,
        "note": "advanced_tasks lists tasks newly dispatched or reconciled as completed; task completion comes from a Phoenix run result, while DoD remains unverified until independently reviewed",
    })).into_response()
}

async fn verify_sprint_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((sprint_id, task_id)): Path<(String, String)>,
    Json(input): Json<VerifySprintTaskRequest>,
) -> Response {
    if let Err(response) = admin_permission(&state, &principal) {
        return response;
    }
    let evidence = input.evidence.trim();
    if evidence.is_empty() || evidence.len() > 16_000 {
        return crate::api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "verification evidence must be non-empty and at most 16000 bytes",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match ledger.get(SPRINTS, &sprint_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return record_not_found("Enterprise sprint", &sprint_id),
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let Some(task) = record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .and_then(|tasks| {
            tasks
                .iter()
                .find(|task| task.get("task_id").and_then(Value::as_str) == Some(task_id.as_str()))
        })
    else {
        return record_not_found("Enterprise sprint task", &task_id);
    };
    if task.get("status").and_then(Value::as_str) != Some("completed") {
        return crate::api_error(
            StatusCode::CONFLICT,
            "a sprint task must have a completed Phoenix run before DoD verification",
        );
    }
    let verification = json!({
        "passed": input.passed, "evidence": evidence,
        "reviewer": crate::memory_owner_for_principal(&principal), "recorded_at": now_seconds(),
    });
    let mut body = record.body.clone();
    if !update_task(&mut body, &task_id, |task| {
        task["dod_verified"] = json!(input.passed);
        task["verification"] = verification.clone();
        if !input.passed {
            task["verification_failed"] = json!(true);
        } else {
            task["verification_failed"] = json!(false);
        }
    }) {
        return crate::api_error(
            StatusCode::CONFLICT,
            "sprint task changed while verification was being recorded",
        );
    }
    derive_sprint_state(&mut body);
    match persist_event(
        &ledger,
        SPRINTS,
        &sprint_id,
        body.get("status")
            .and_then(Value::as_str)
            .unwrap_or(&record.state),
        body.clone(),
        Some(record.version),
        if input.passed {
            "sprint_task_verified"
        } else {
            "sprint_task_verification_failed"
        },
        json!({"task_id": task_id, "evidence": evidence}),
    )
    .await
    {
        Ok(updated) => {
            let updated_task = updated
                .body
                .get("tasks")
                .and_then(Value::as_array)
                .and_then(|tasks| {
                    tasks.iter().find(|task| {
                        task.get("task_id").and_then(Value::as_str) == Some(task_id.as_str())
                    })
                })
                .cloned()
                .unwrap_or(Value::Null);
            Json(json!({"sprint": updated.body, "task": updated_task, "journal_warning": Value::Null})).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

async fn retry_sprint_task(
    State(state): State<AppState>,
    principal: Principal,
    Path((sprint_id, task_id)): Path<(String, String)>,
) -> Response {
    if let Err(response) = admin_permission(&state, &principal) {
        return response;
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let record = match ledger.get(SPRINTS, &sprint_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return record_not_found("Enterprise sprint", &sprint_id),
        Err(error) => return crate::routes::parity::map_error(error),
    };
    let Some(task) = record
        .body
        .get("tasks")
        .and_then(Value::as_array)
        .and_then(|tasks| {
            tasks
                .iter()
                .find(|task| task.get("task_id").and_then(Value::as_str) == Some(task_id.as_str()))
        })
    else {
        return record_not_found("Enterprise sprint task", &task_id);
    };
    if task.get("status").and_then(Value::as_str) != Some("failed") {
        return crate::api_error(StatusCode::CONFLICT, "only a failed task can be retried");
    }
    let mut body = record.body.clone();
    update_task(&mut body, &task_id, |task| {
        task["status"] = json!("pending");
        task["dispatch_state"] = json!("idle");
        task["run_id"] = Value::Null;
        task["thread_id"] = Value::Null;
        task["dispatch_started_at"] = Value::Null;
        task["execution_output"] = json!("");
        task["actual_tokens"] = json!(0);
        task["dod_verified"] = json!(false);
        task["verification_failed"] = json!(false);
    });
    derive_sprint_state(&mut body);
    let state_name = body
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("active")
        .to_owned();
    match persist_event(
        &ledger,
        SPRINTS,
        &sprint_id,
        &state_name,
        body,
        Some(record.version),
        "sprint_task_retry_requested",
        json!({"task_id": task_id}),
    )
    .await
    {
        Ok(updated) => {
            Json(json!({"sprint": updated.body, "journal_warning": Value::Null})).into_response()
        }
        Err(error) => crate::routes::parity::map_error(error),
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/enterprise/missions/pipeline", get(pipeline))
        .route(
            "/api/enterprise/missions/decompose",
            post(decompose_mission),
        )
        .route("/api/enterprise/sprints/compile", post(compile_sprint))
        .route(
            "/api/enterprise/sprints/{sprint_id}/step",
            post(step_sprint),
        )
        .route(
            "/api/enterprise/sprints/{sprint_id}/tasks/{task_id}/verify",
            post(verify_sprint_task),
        )
        .route(
            "/api/enterprise/sprints/{sprint_id}/tasks/{task_id}/retry",
            post(retry_sprint_task),
        )
}
