//! Remaining operator surfaces the shared frontend calls.
//!
//! Every route here is durable, owner-scoped and journalled through the capability
//! ledger, except where a stronger existing contract is available and used instead:
//!
//! * run cancellation delegates to [`phoenix_storage::RunRepository::request_run_cancellation`],
//!   so the run lifecycle stays authoritative (the ledger only records the intent);
//! * native goal contracts read through the owner-scoped goal-contract repository when a
//!   `goal_id` is given; Alpha-style objective contracts use the SurrealDB capability ledger.
//!
//! Where a surface is *state-only* - it records and advances operator state but does not
//! run a model - the response says so (`"executor"`, `"state_only": true`) and the parity
//! document lists it as such. None of these routes fabricate results.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;
use phoenix_identity::{Action, Permission, PrincipalKind, Resource, Role};
use phoenix_tools::{ApprovalState, Origin, ToolInvocation, ToolRegistry};
use tokio_util::sync::CancellationToken;

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, map_error, mutate, new_id, not_found,
    ok, record_json, required_str, unavailable, validate_credential_reference,
};
use crate::AppState;

const HANDOFF: &str = "bot_handoff";
const ROUTING: &str = "bot_task_routing";
const BACKGROUND_JOB: &str = "background_job";
pub(crate) const BACKGROUND_JOB_QUEUE_MULTIPLIER: usize = 32;
const MISSION: &str = "mission";
const MCP_SERVER: &str = "mcp_server";
const MOD_COMMAND: &str = "mod_command";
const MOD_HOLD: &str = "mod_hold";
const EVOLUTION: &str = "evolution_ledger_entry";
const GROUP_RUN: &str = "group_run";
const PEER_EVENT: &str = "peer_event";
const SCENARIO: &str = "subagent_scenario";
const ANOMALY: &str = "supervision_anomaly";
const ARTIFACT_ARCHIVE: &str = "run_artifact_archive";
const LINK: &str = "group_project_link";
const MERGE: &str = "group_merge";

/// The remaining operator surfaces.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/bots/handoff", post(bot_handoff))
        .route("/api/bots/route-task", post(bot_route_task))
        .route("/api/bots/working", get(bots_working))
        .route("/api/channels/connections", get(channel_connections))
        .route("/api/jobs", get(list_jobs).post(create_job))
        .route("/api/jobs/{job_id}/cancel", post(cancel_job))
        .route("/api/missions", get(list_missions).post(create_mission))
        .route("/api/mcp/config", get(mcp_config))
        .route("/api/mcp/config/servers", get(list_mcp_servers).post(add_mcp_server))
        .route("/api/mods/commands", get(list_mod_commands))
        .route("/api/mods/holds/{scope}/{target}", post(place_mod_hold))
        .route("/api/evolution/ledger", get(evolution_ledger))
        .route("/api/goals/contracts", get(goal_contracts))
        .route(
            "/api/groups/{name}/runs",
            get(group_runs).post(create_group_run),
        )
        .route("/api/groups/{name}/runs/{run_id}", get(get_group_run))
        .route("/api/groups/by-project/{project_id}", post(link_group_to_project))
        .route("/api/groups/{name}/merge", post(merge_group))
        .route("/api/jobs/{job_id}", get(get_job))
        .route("/api/jobs/{job_id}/logs", get(job_logs))
        .route("/api/groups/{name}/runs/{run_id}/cancel", post(cancel_group_run))
        .route("/api/intelligence/control-plane", get(intelligence_control_plane))
        .route("/api/models/providers", get(list_providers))
        .route("/api/models/providers/configure", post(configure_provider))
        .route(
            "/api/models/providers/credentials-storage",
            get(credentials_storage),
        )
        .route("/api/models/free/probe", post(free_probe))
        .route("/api/models/local/health", get(local_health))
        .route("/api/peer-network/events", get(peer_events))
        .route("/api/subagents/scenarios", get(list_scenarios))
        .route("/api/supervision/anomalies", get(list_anomalies))

        .route(
            "/api/threads/{thread_id}/runs/{run_id}/artifacts/archive",
            get(read_archive).post(archive_run_artifacts),
        )
}

async fn bot_handoff(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if state.auth.is_enabled()
        && !principal.has_role(Role::Admin)
        && !state.auth.allows(
            &principal,
            Permission::new(Resource::Bots, Action::Admin),
        )
    {
        return crate::api_error(
            axum::http::StatusCode::FORBIDDEN,
            "bot task handoff requires an administrator",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if serde_json::to_vec(&body).map_or(true, |encoded| encoded.len() > 64 * 1024) {
        return bad("the handoff payload must be at most 64 KiB");
    }
    let field = |primary: &str, legacy: &str| {
        body.get(primary)
            .or_else(|| body.get(legacy))
            .and_then(Value::as_str)
            .map(str::trim)
    };
    let Some(from) = field("from_bot", "from").filter(|value| !value.is_empty()) else {
        return bad("`from_bot` is required and must be a non-empty string");
    };
    let Some(to) = field("to_bot", "to").filter(|value| !value.is_empty()) else {
        return bad("`to_bot` is required and must be a non-empty string");
    };
    let objective = body
        .get("objective")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            body.get("note")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
        })
        .or_else(|| {
            body.get("task")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
        })
        .unwrap_or("Legacy Phoenix handoff request (no objective supplied)");
    if from.len() > 64 || to.len() > 64 || objective.len() > 2_000 {
        return bad("bot names or objective exceed their allowed length");
    }
    if from.eq_ignore_ascii_case(to) {
        return bad("`from_bot` and `to_bot` must name different bots");
    }
    let optional_text = |field: &str, max: usize| -> Result<String, Response> {
        match body.get(field) {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(value)) if value.len() <= max => Ok(value.clone()),
            Some(Value::String(_)) => Err(bad(format!("`{field}` exceeds {max} bytes"))),
            Some(_) => Err(bad(format!("`{field}` must be a string"))),
        }
    };
    let context_summary = match optional_text("context_summary", 20_000) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let handoff_notes = match optional_text("handoff_notes", 5_000) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let optional_list = |field: &str| -> Result<Vec<String>, Response> {
        match body.get(field) {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(Value::Array(values)) if values.len() <= 100 => values
                .iter()
                .map(|value| match value.as_str() {
                    Some(text) if !text.trim().is_empty() && text.len() <= 2_000 => {
                        Ok(text.trim().to_owned())
                    }
                    _ => Err(bad(format!(
                        "`{field}` must contain at most 100 non-empty strings of at most 2000 bytes"
                    ))),
                })
                .collect(),
            Some(Value::Array(_)) => Err(bad(format!("`{field}` may contain at most 100 entries"))),
            Some(_) => Err(bad(format!("`{field}` must be an array of strings"))),
        }
    };
    let artifacts = match optional_list("artifacts") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let acceptance_criteria = match optional_list("acceptance_criteria") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let bots = state.bots();
    let sender = match bots.get_bot_by_name(from).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return not_found(format!("sender bot `{from}`")),
        Err(error) => return crate::phoenix_error(error),
    };
    let recipient = match bots.get_bot_by_name(to).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return not_found(format!("recipient bot `{to}`")),
        Err(error) => return crate::phoenix_error(error),
    };
    let recipient_state = phoenix_core::workforce::BotState::parse(&recipient.state);
    if !matches!(
        recipient_state,
        Some(phoenix_core::workforce::BotState::Active | phoenix_core::workforce::BotState::Sleeping)
    ) {
        return crate::api_error(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            format!("recipient bot `{}` is not dispatchable", recipient.name),
        );
    }
    if recipient.paused_at.is_some() {
        return crate::api_error(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            format!("recipient bot `{}` is paused and cannot accept a handoff", recipient.name),
        );
    }
    if recipient_state == Some(phoenix_core::workforce::BotState::Sleeping) {
        if let Err(error) = bots
            .wake_bot(&recipient.id, &principal.id.to_string())
            .await
        {
            return crate::phoenix_error(error);
        }
    }
    let id = new_id("handoff");
    let task_id = field("task_id", "task")
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("legacy-{id}"));
    if task_id.len() > 128 {
        return bad("`task_id` exceeds 128 bytes");
    }
    let record = json!({
        "handoff_id": id,
        "task_id": task_id,
        "from_bot": sender.name,
        "to_bot": recipient.name,
        "objective": objective,
        "context_summary": context_summary,
        "artifacts": artifacts,
        "acceptance_criteria": acceptance_criteria,
        "handoff_notes": handoff_notes,
        "status": "accepted",
    });
    match ledger
        .put_and_append_event(
            HANDOFF,
            &id,
            "accepted",
            record.clone(),
            Some(0),
            "task_handoff_accepted",
            json!({
                "task_id": task_id,
                "from_bot": sender.name,
                "to_bot": recipient.name,
            }),
        )
        .await
    {
        Ok((stored, _event)) => {
            let mut package = record;
            if let Some(object) = package.as_object_mut() {
                object.insert("created_at".into(), json!(stored.created_at));
                object.insert("version".into(), json!(stored.version));
            }
            created(package)
        }
        Err(error) => map_error(error),
    }
}

async fn bot_route_task(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let task = match required_str(&body, "task") {
        Ok(task) => task,
        Err(response) => return response,
    };
    let bot = match required_str(&body, "bot") {
        Ok(bot) => bot,
        Err(_) => {
            return bad(
                "`bot` is required here; capability-matched selection is served by /api/bots/{bot_id}/route-task",
            )
        }
    };
    let id = new_id("routing");
    let record = json!({
        "task": task,
        "bot": bot,
        "role": body.get("role").cloned().unwrap_or(Value::Null),
        "reason": body.get("reason").cloned().unwrap_or(Value::Null),
        "state": "assigned",
        "at": crate::routes::iso_now(),
    });
    match ledger.put(ROUTING, &id, "assigned", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, ROUTING, &id, "task_routed", json!({"bot": bot})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn bots_working(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let handoffs = match ledger.list(HANDOFF, Some("offered"), 500).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let routings = match ledger.list(ROUTING, Some("assigned"), 500).await {
        Ok(rows) => rows,
        Err(error) => return map_error(error),
    };
    let mut working: BTreeMap<String, usize> = BTreeMap::new();
    for handoff in &handoffs {
        if let Some(to) = handoff.body.get("to").and_then(Value::as_str) {
            *working.entry(to.to_owned()).or_default() += 1;
        }
    }
    for routing in &routings {
        if let Some(bot) = routing.body.get("bot").and_then(Value::as_str) {
            *working.entry(bot.to_owned()).or_default() += 1;
        }
    }
    let rows: Vec<Value> = working
        .iter()
        .map(|(bot, open)| json!({"bot": bot, "open_items": open}))
        .collect();
    ok(json!({
        "working": rows,
        "count": rows.len(),
        "source": "capability ledger (open handoffs and task routings)",
    }))
}

async fn channel_connections(State(state): State<AppState>, principal: Principal) -> Response {
    let _ = principal;
    let manager = state.channels.read().await;
    let health = manager.health().await;
    let mut rows = Vec::new();
    for (id, status) in health {
        rows.push(json!({
            "channel_id": id,
            "status": serde_json::to_value(&status).unwrap_or(Value::Null),
        }));
    }
    ok(json!({"connections": rows, "count": rows.len()}))
}

async fn list_jobs(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    if !job_permission(&state, &principal, Action::Read) {
        return job_authorization_error(&principal);
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let limit = params
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, 100);
    let requested_status = params.get("status").or(params.get("state")).map(|value| value.to_ascii_lowercase());
    let status = requested_status.as_deref().filter(|value| matches!(*value, "queued" | "running" | "completed" | "failed" | "timed_out" | "cancelled"));
    match ledger
        .list(BACKGROUND_JOB, status, 500)
        .await
    {
        Ok(jobs) => {
            let tag = params.get("tag").map(String::as_str);
            let rows: Vec<Value> = jobs.iter()
                .filter(|job| tag.is_none_or(|tag| job.body.get("tags").and_then(Value::as_array).is_some_and(|tags| tags.iter().any(|value| value.as_str() == Some(tag)))))
                .take(limit)
                .map(job_result_json)
                .collect();
            ok(json!(rows))
        }
        Err(error) => map_error(error),
    }
}

async fn create_job(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if !job_permission(&state, &principal, Action::Create) {
        return job_authorization_error(&principal);
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let (program, args, command_record) = match body.get("command") {
        Some(Value::String(command)) if command.len() <= 16 * 1024 => match parse_job_command(command) {
            Ok((program, args)) => (program, args, json!(command)),
            Err(message) => return bad(message),
        },
        Some(Value::String(_)) => return bad("command exceeds 16 KiB"),
        Some(Value::Array(values)) if !values.is_empty() && values.len() <= 101 => {
            let Some(words) = values.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else {
                return bad("command array must contain only strings");
            };
            if words.iter().any(|word| word.is_empty() || word.len() > 16 * 1024 || word.contains('\0')) {
                return bad("command array entries must be non-empty, contain no NUL, and stay within 16 KiB");
            }
            (words[0].to_owned(), words[1..].iter().map(|word| (*word).to_owned()).collect(), json!(words))
        }
        Some(Value::Array(_)) => return bad("command array must contain 1 to 101 entries"),
        _ => return bad("`command` must be a command string or a non-empty array of literal arguments"),
    };
    let env = match body.get("env") {
        None => BTreeMap::new(),
        Some(Value::Object(values)) if values.len() <= 64 => {
            let mut env = BTreeMap::new();
            let mut total_bytes = 0usize;
            for (key, value) in values {
                let Some(value) = value.as_str() else { return bad("job env values must be strings"); };
                if !valid_job_env_name(key) || value.len() > 16 * 1024 || value.contains('\0') {
                    return bad("job env names must be valid identifiers and values must be NUL-free and at most 16 KiB");
                }
                total_bytes = total_bytes.saturating_add(key.len()).saturating_add(value.len());
                if total_bytes > 128 * 1024 { return bad("job environment exceeds 128 KiB"); }
                env.insert(key.clone(), value.to_owned());
            }
            env
        }
        Some(Value::Object(_)) => return bad("job environment may contain at most 64 variables"),
        Some(_) => return bad("env must be an object mapping variable names to strings"),
    };
    let tags = match body.get("tags") {
        None => json!([]),
        Some(Value::Array(tags)) if tags.len() <= 32 && tags.iter().all(|tag| tag.as_str().is_some_and(|tag| !tag.trim().is_empty() && tag.len() <= 128)) => json!(tags),
        Some(_) => return bad("tags must be an array of at most 32 non-empty strings (128 characters each)"),
    };
    let working_dir = match body.get("working_dir") {
        None | Some(Value::Null) => None,
        Some(Value::String(path)) if !path.trim().is_empty() && path.len() <= 1024 => Some(path.clone()),
        Some(_) => return bad("working_dir must be a non-empty path of at most 1024 characters"),
    };
    let title = match body.get("title") {
        None => "Background Task",
        Some(Value::String(title)) => title.trim(),
        Some(_) => return bad("title must be a string"),
    };
    if title.is_empty() || title.len() > 256 {
        return bad("title must contain 1 to 256 characters");
    }
    let timeout_seconds = match body.get("timeout_seconds") {
        None => 300,
        Some(value) => match value.as_f64() {
            Some(seconds) if seconds.is_finite() && (1.0..=3600.0).contains(&seconds) => seconds.ceil() as u64,
            _ => return bad("timeout_seconds must be a finite number from 1 through 3600"),
        },
    };
    let priority = match body.get("priority") {
        None => "normal".to_owned(),
        Some(Value::String(priority)) => priority.to_ascii_lowercase(),
        Some(_) => return bad("priority must be a string"),
    };
    if !matches!(priority.as_str(), "critical" | "low" | "normal" | "high") {
        return bad("priority must be critical, high, normal, or low");
    }
    if !state.tools.is_registered("exec_command") {
        return unavailable("the managed exec_command tool is not registered");
    }
    if !state.config.security.allow_shell || state.config.tools.shell_allowlist.is_empty() {
        return crate::api_error(StatusCode::FORBIDDEN, "host jobs require security.allow_shell=true and a non-empty tools.shell_allowlist");
    }
    let queue_permit = match state.background_job_queue_admission.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => return (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "5")], Json(json!({"error":"background job queue is full"}))).into_response(),
    };
    let id = new_id("job");
    let now = crate::routes::iso_now();
    let title = title.to_owned();
    let record = json!({
        "job_id": id,
        "title": title,
        "command": command_record,
        "environment_keys": env.keys().cloned().collect::<Vec<_>>(),
        "program": program,
        "args": args,
        "working_dir": working_dir,
        "tags": tags,
        "priority": priority,
        "timeout_seconds": timeout_seconds,
        "stdout": "",
        "stderr": "",
        "exit_code": 0,
        "execution_seconds": 0.0,
        "error": Value::Null,
        "created_at": now,
        "started_at": Value::Null,
        "completed_at": Value::Null,
    });
    match ledger.put_and_append_event(BACKGROUND_JOB, &id, "queued", record, Some(0), "job_queued", json!({"priority":priority})).await {
        Ok((record, _)) => {
            let cancellation = CancellationToken::new();
            if let Ok(mut active) = state.background_job_cancellations.lock() {
                active.insert(id.clone(), cancellation.clone());
            } else {
                return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({"error":"job cancellation registry is unavailable"}))).into_response();
            }
            let worker_ledger = ledger.clone();
            let worker_tools = state.tools.clone();
            let worker_id = id.clone();
            let owner_id = principal.id.to_string();
            let execution_dispatcher = state.background_job_dispatcher.clone();
            let worker_priority = priority.clone();
            let cancellation_registry = state.background_job_cancellations.clone();
            let worker_program = record.body["program"].as_str().unwrap_or_default().to_owned();
            let worker_args = record.body["args"].as_array().cloned().unwrap_or_default();
            let worker_args = worker_args.iter().filter_map(Value::as_str).map(str::to_owned).collect();
            let worker_env = env;
            tokio::spawn(async move {
                let execution_permit = match execution_dispatcher
                    .acquire(&worker_priority, cancellation.clone())
                    .await
                {
                    Some(permit) => permit,
                    None => {
                        drop(queue_permit);
                        remove_job_cancellation(&cancellation_registry, &worker_id);
                        return;
                    }
                };
                drop(queue_permit);
                run_background_job(worker_tools, worker_ledger, worker_id.clone(), owner_id, worker_program, worker_args, worker_env, working_dir, timeout_seconds, cancellation).await;
                remove_job_cancellation(&cancellation_registry, &worker_id);
                drop(execution_permit);
            });
            ok(json!({"status":"queued","job_id":id,"title":title,"priority":priority,"timeout_seconds":timeout_seconds}))
        }
        Err(error) => map_error(error),
    }
}

fn remove_job_cancellation(
    registry: &std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, CancellationToken>>>,
    job_id: &str,
) {
    if let Ok(mut active) = registry.lock() {
        active.remove(job_id);
    }
}

async fn cancel_job(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    if !job_permission(&state, &principal, Action::Cancel) {
        return job_authorization_error(&principal);
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let job = match load(&ledger, BACKGROUND_JOB, &job_id).await {
        Ok(job) => job,
        Err(response) => return response,
    };
    if matches!(job.state.as_str(), "cancelled" | "completed" | "failed" | "timed_out") {
        return not_found(format!("job `{job_id}` not found or already finished"));
    }
    let session_id = job.body.get("session_id").and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok());
    if let Ok(active) = state.background_job_cancellations.lock() {
        if let Some(token) = active.get(&job_id) { token.cancel(); }
    }
    if let Some(session_id) = session_id { let _ = state.tools.terminate_exec_session(session_id).await; }
    let mut current = job;
    for _ in 0..3 {
        let mut body = current.body.clone();
        body["completed_at"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
        match ledger.put_and_append_event(BACKGROUND_JOB, &job_id, "cancelled", body, Some(current.version), "job_cancelled", json!({"requested_at":crate::routes::iso_now()})).await {
            Ok((_updated, _)) => return ok(json!({"status":"cancelled","job_id":job_id})),
            Err(error) if error.to_string().contains("version_conflict") => {
                match ledger.get(BACKGROUND_JOB, &job_id).await {
                    Ok(Some(latest)) if !matches!(latest.state.as_str(), "cancelled" | "completed" | "failed" | "timed_out") => current = latest,
                    Ok(Some(_latest)) => return not_found(format!("job `{job_id}` not found or already finished")),
                    Ok(None) => return not_found(format!("job `{job_id}`")),
                    Err(error) => return map_error(error),
                }
            }
            Err(error) => return map_error(error),
        }
    }
    conflict(format!("job `{job_id}` changed during cancellation; retry"))
}
async fn list_missions(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    match ledger
        .list(MISSION, params.get("state").map(String::as_str), limit)
        .await
    {
        Ok(missions) => {
            let rows: Vec<Value> = missions.iter().map(record_json).collect();
            ok(json!({"missions": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn create_mission(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let objective = match required_str(&body, "objective") {
        Ok(objective) => objective,
        Err(response) => return response,
    };
    let id = new_id("mission");
    let record = json!({
        "objective": objective,
        "constraints": body.get("constraints").cloned().unwrap_or_else(|| json!([])),
        "success_criteria": body.get("success_criteria").cloned().unwrap_or_else(|| json!([])),
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(MISSION, &id, "planned", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, MISSION, &id, "mission_created", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn mcp_config(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let servers = match ledger.list(MCP_SERVER, None, 200).await {
        Ok(servers) => servers,
        Err(error) => return map_error(error),
    };
    let rows: Vec<Value> = servers.iter().map(record_json).collect();
    ok(json!({
        "config": {
            "servers": rows,
            "count": rows.len(),
        },
        "note": "server definitions are stored in the capability ledger; transport credentials are not stored here",
    }))
}

async fn list_mcp_servers(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(MCP_SERVER, None, 200).await {
        Ok(servers) => {
            let rows: Vec<Value> = servers.iter().map(record_json).collect();
            ok(json!({"servers": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn add_mcp_server(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let name = match required_str(&body, "name") {
        Ok(name) => name,
        Err(response) => return response,
    };
    if body.get("api_key").is_some()
        || body.get("token").is_some()
        || body.get("secret").is_some()
        || body.get("password").is_some()
    {
        return bad(
            "do not send credentials here; submit them through /api/credentials/submit and reference the credential id",
        );
    }
    if let Some(credential_ref) = body.get("credential_ref").and_then(Value::as_str) {
        if let Err(response) = validate_credential_reference(&ledger, credential_ref).await {
            return response;
        }
    }
    // The record id is the server name: `PUT /api/mcp/config/server` and
    // `DELETE /api/mcp/config/servers/{name}` address servers by name, so a generated
    // id here would make both of them 404 on a server this route had just created.
    if let Ok(Some(_)) = ledger.get(MCP_SERVER, &name).await {
        return conflict(format!("an MCP server named `{name}` already exists"));
    }
    let record = json!({
        "name": name,
        "transport": body.get("transport").cloned().unwrap_or(json!("stdio")),
        "command": body.get("command").cloned().unwrap_or(Value::Null),
        "url": body.get("url").cloned().unwrap_or(Value::Null),
        "credential_ref": body.get("credential_ref").cloned().unwrap_or(Value::Null),
    });
    match ledger.put(MCP_SERVER, &name, "configured", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, MCP_SERVER, &name, "server_configured", json!({})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn list_mod_commands(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(MOD_COMMAND, None, 200).await {
        Ok(commands) => {
            let rows: Vec<Value> = commands.iter().map(record_json).collect();
            ok(json!({"commands": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn place_mod_hold(
    State(state): State<AppState>,
    principal: Principal,
    Path((scope, target)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let reason = body.get("reason").and_then(Value::as_str).unwrap_or("operator hold").to_owned();
    let id = new_id("hold");
    let record = json!({
        "scope": scope,
        "target": target,
        "reason": reason,
        "placed_at": crate::routes::iso_now(),
    });
    match ledger.put(MOD_HOLD, &id, "held", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, MOD_HOLD, &id, "hold_placed", json!({"scope": scope, "target": target})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn evolution_ledger(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(EVOLUTION, None, 200).await {
        Ok(entries) => {
            let rows: Vec<Value> = entries.iter().map(record_json).collect();
            ok(json!({"entries": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn goal_contracts(
    State(state): State<AppState>,
    principal: Principal,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    if let Err(response) = super::goals_ext::require_goal_contract_permission(
        &state,
        &principal,
        phoenix_identity::Action::Read,
    ) {
        return response;
    }
    if let Some(goal_id) = params.get("goal_id") {
        let repository = match state.goal_contract_repository.as_ref() {
            Some(repository) => repository
                .scoped_to(&crate::memory_owner_for_principal(&principal)),
            None => {
                return super::unavailable(
                    "the goal-contract repository is not configured for this installation",
                )
            }
        };
        let parsed: phoenix_core::GoalId = match goal_id.parse() {
            Ok(parsed) => parsed,
            Err(_) => return bad(format!("`{goal_id}` is not a valid goal id")),
        };
        return match repository.list_goal_contracts(parsed).await {
            Ok(contracts) => {
                let rows: Vec<Value> = contracts
                    .iter()
                    .map(|contract| {
                        json!({
                            "id": contract.id,
                            "goal_id": contract.goal_id,
                            "criteria": contract.criteria,
                            "verification": contract.verification,
                            "state": contract.state,
                            "created_at": contract.created_at,
                        })
                    })
                    .collect();
                ok(json!({"goal_id": goal_id, "contracts": rows, "count": rows.len()}))
            }
            Err(error) => map_error(error),
        };
    }

    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list("goal_contract_projection", None, 500).await {
        Ok(contracts) => {
            let rows: Vec<Value> = contracts
                .iter()
                .map(super::goals_ext::alpha_contract_json)
                .collect();
            ok(Value::Array(rows))
        }
        Err(error) => map_error(error),
    }
}

async fn group_runs(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let limit = limit_from(params.get("limit").map(String::as_str));
    let all = match ledger.list(GROUP_RUN, None, 500).await {
        Ok(all) => all,
        Err(error) => return map_error(error),
    };
    let rows: Vec<Value> = all
        .iter()
        .filter(|record| record.body.get("group").and_then(Value::as_str) == Some(name.as_str()))
        .take(limit)
        .map(record_json)
        .collect();
    ok(json!({"group": name, "runs": rows, "count": rows.len()}))
}

async fn cancel_group_run(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, run_id)): Path<(String, String)>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let run = match load(&ledger, GROUP_RUN, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    if run.body.get("group").and_then(Value::as_str) != Some(name.as_str()) {
        return not_found(format!("run `{run_id}` in group `{name}`"));
    }
    if matches!(run.state.as_str(), "cancelled" | "completed" | "failed") {
        return conflict(format!("run `{run_id}` is already `{}`", run.state));
    }
    match mutate(&ledger, GROUP_RUN, &run_id, |current| {
        current["state"] = json!("cancelled");
        current["cancelled_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(updated) => {
            let _ = journal(&ledger, GROUP_RUN, &run_id, "group_run_cancelled", json!({"group": name})).await;
            ok(record_json(&updated))
        }
        Err(response) => response,
    }
}

async fn intelligence_control_plane(
    State(state): State<AppState>,
    principal: Principal,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let collections = [
        "completion_scope",
        "project_perpetual",
        "project_meta_compiler",
        "harness_bundle",
        "harness_candidate",
        "arena_run",
        "background_job",
        "mission",
    ];
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for collection in collections {
        match ledger.list(collection, None, 500).await {
            Ok(rows) => {
                counts.insert(collection.to_owned(), rows.len());
            }
            Err(error) => return map_error(error),
        }
    }
    ok(json!({
        "plane": "capability",
        "backend": "surrealdb",
        "collections": counts,
        "state_only": true,
        "detail": "counts describe durable capability state; the control plane does not dispatch model work",
    }))
}

async fn list_providers(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list("model_provider", None, 200).await {
        Ok(providers) => {
            let rows: Vec<Value> = providers.iter().map(record_json).collect();
            ok(json!({
                "providers": rows,
                "count": rows.len(),
                "secrets": "provider credentials are never returned; see /api/models/providers/credentials-storage",
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn configure_provider(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let provider = match required_str(&body, "provider") {
        Ok(provider) => provider,
        Err(response) => return response,
    };
    for forbidden in ["api_key", "apikey", "key", "token", "secret", "password"] {
        if body.get(forbidden).is_some() {
            return bad(
                "provider secrets must be submitted through /api/credentials/submit and referenced by `credential_ref`",
            );
        }
    }
    if let Some(credential_ref) = body.get("credential_ref").and_then(Value::as_str) {
        if let Err(response) = validate_credential_reference(&ledger, credential_ref).await {
            return response;
        }
    }
    let id = provider.clone();
    let record = json!({
        "provider": provider,
        "base_url": body.get("base_url").cloned().unwrap_or(Value::Null),
        "models": body.get("models").cloned().unwrap_or_else(|| json!([])),
        "credential_ref": body.get("credential_ref").cloned().unwrap_or(Value::Null),
        "configured_at": crate::routes::iso_now(),
    });
    let existing = match ledger.get("model_provider", &id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    let version = existing.as_ref().map(|record| record.version);
    match ledger.put("model_provider", &id, "configured", record, version).await {
        Ok(record) => {
            let _ = journal(&ledger, "model_provider", &id, "provider_configured", json!({})).await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn credentials_storage(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    ok(json!({
        "storage": ["environment (PHOENIX_* variables)", "credential vault via /api/credentials/submit"],
        "returns_secrets": false,
        "detail": "Phoenix never returns provider secrets through an API response; routes accept only a credential_ref.",
    }))
}

async fn free_probe(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let provider = body.get("provider").and_then(Value::as_str).unwrap_or("all").to_owned();
    let id = new_id("probe");
    let record = json!({
        "provider": provider,
        "state": "requested",
        "state_only": true,
        "at": crate::routes::iso_now(),
    });
    match ledger.put("model_free_probe", &id, "requested", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, "model_free_probe", &id, "probe_requested", json!({"provider": provider})).await;
            (
                axum::http::StatusCode::ACCEPTED,
                Json(json!({
                    "request_id": id,
                    "state": "requested",
                    "state_only": true,
                    "detail": "the probe is recorded; outbound provider probing is not wired to this route",
                    "record": record_json(&record),
                })),
            )
                .into_response()
        }
        Err(error) => map_error(error),
    }
}

async fn local_health(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    ok(json!({
        "checked": false,
        "endpoints": [],
        "detail": "no local model endpoint health probe is wired; configure one through /api/models/providers/configure",
    }))
}

async fn peer_events(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(PEER_EVENT, None, 200).await {
        Ok(events) => {
            let rows: Vec<Value> = events.iter().map(record_json).collect();
            ok(json!({"events": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn list_scenarios(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(SCENARIO, None, 200).await {
        Ok(scenarios) => {
            let rows: Vec<Value> = scenarios.iter().map(record_json).collect();
            ok(json!({"scenarios": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn list_anomalies(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match ledger.list(ANOMALY, None, 200).await {
        Ok(anomalies) => {
            let rows: Vec<Value> = anomalies.iter().map(record_json).collect();
            ok(json!({"anomalies": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}


async fn archive_run_artifacts(
    State(state): State<AppState>,
    principal: Principal,
    Path((thread_id, run_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = format!("{thread_id}:{run_id}");
    let record = json!({
        "thread_id": thread_id,
        "run_id": run_id,
        "reason": body.get("reason").cloned().unwrap_or(Value::Null),
        "requested_at": crate::routes::iso_now(),
    });
    let existing = match ledger.get(ARTIFACT_ARCHIVE, &id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    if let Some(existing) = &existing {
        if existing.state == "archived" {
            return ok(json!({"thread_id": thread_id, "run_id": run_id, "state": "archived", "changed": false}));
        }
    }
    let version = existing.as_ref().map(|record| record.version);
    match ledger.put(ARTIFACT_ARCHIVE, &id, "archived", record, version).await {
        Ok(record) => {
            let _ = journal(&ledger, ARTIFACT_ARCHIVE, &id, "artifacts_archived",
                json!({"thread_id": record.body["thread_id"], "run_id": record.body["run_id"]})).await;
            ok(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}
async fn create_group_run(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let objective = match required_str(&body, "objective") {
        Ok(objective) => objective,
        Err(response) => return response,
    };
    let id = body
        .get("run_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| new_id("grun"));
    let record = json!({
        "run_id": id,
        "group": name,
        "objective": objective,
        "members": body.get("members").cloned().unwrap_or_else(|| json!([])),
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(GROUP_RUN, &id, "queued", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, GROUP_RUN, &id, "group_run_created",
                json!({"group": name})).await;
            created(json!({
                "run": record_json(&record),
                "dispatch": "pending",
                "detail": "the run is durable; group execution belongs to the swarm runtime",
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn get_group_run(
    State(state): State<AppState>,
    principal: Principal,
    Path((name, run_id)): Path<(String, String)>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let run = match load(&ledger, GROUP_RUN, &run_id).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    if run.body.get("group").and_then(Value::as_str) != Some(name.as_str()) {
        return not_found(format!("run `{run_id}` in group `{name}`"));
    }
    let events = ledger.events(GROUP_RUN, &run_id, 0, 200).await;
    let mut value = record_json(&run);
    if let Ok(events) = events {
        value["events"] = json!(events.iter().map(super::event_json).collect::<Vec<_>>());
    }
    ok(value)
}

async fn link_group_to_project(
    State(state): State<AppState>,
    principal: Principal,
    Path(project_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let group = match required_str(&body, "group") {
        Ok(group) => group,
        Err(response) => return response,
    };
    let id = format!("{project_id}:{group}");
    let record = json!({
        "project_id": project_id,
        "group": group,
        "linked_at": crate::routes::iso_now(),
    });
    match ledger.put(LINK, &id, "linked", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, LINK, &id, "group_linked",
                json!({"project_id": record.body["project_id"]})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn merge_group(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let into = match required_str(&body, "into") {
        Ok(into) => into,
        Err(response) => return response,
    };
    if into == name {
        return bad("a group cannot be merged into itself");
    }
    // A merge is a membership move, so it goes through the group repository rather than
    // producing a note. Both groups must exist; active members of the source that the
    // target does not already hold are added to the target with their role. The source
    // group is deliberately left in place: deleting a group (and its transcript) is a
    // destructive act that a merge should not perform implicitly.
    let repository = state.groups();
    let source = match repository.get_group_by_name(&name).await {
        Ok(Some(group)) => group,
        Ok(None) => return not_found(format!("group `{name}`")),
        Err(error) => return map_error(error),
    };
    let target = match repository.get_group_by_name(&into).await {
        Ok(Some(group)) => group,
        Ok(None) => return not_found(format!("group `{into}`")),
        Err(error) => return map_error(error),
    };
    let source_members = match repository.list_group_members(&source.id).await {
        Ok(members) => members,
        Err(error) => return map_error(error),
    };
    let target_members = match repository.list_group_members(&target.id).await {
        Ok(members) => members,
        Err(error) => return map_error(error),
    };
    let present: std::collections::BTreeSet<String> =
        target_members.into_iter().map(|member| member.bot_name).collect();
    let mut moved: Vec<String> = Vec::new();
    let mut already_present: Vec<String> = Vec::new();
    for member in source_members {
        if member.state != "active" {
            continue;
        }
        if present.contains(&member.bot_name) {
            already_present.push(member.bot_name);
            continue;
        }
        match repository
            .add_group_member(&target.id, &member.bot_name, member.role.as_deref())
            .await
        {
            Ok(()) => moved.push(member.bot_name),
            Err(error) => return map_error(error),
        }
    }

    let id = new_id("merge");
    let record = json!({
        "source": name,
        "target": into,
        "moved": moved,
        "already_present": already_present,
        "source_group": "unchanged",
        "detail": "membership was copied into the target; the source group and its transcript are untouched",
        "merged_at": crate::routes::iso_now(),
    });
    match ledger.put(MERGE, &id, "applied", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, MERGE, &id, "group_merged",
                json!({"source": name, "target": into, "moved": moved.len()})).await;
            created(json!({
                "merge_id": id,
                "source": name,
                "target": into,
                "moved": moved,
                "already_present": already_present,
                "source_group": "unchanged",
                "record": record_json(&record),
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn get_job(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    if !job_permission(&state, &principal, Action::Read) { return job_authorization_error(&principal); }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, BACKGROUND_JOB, &job_id).await {
        Ok(job) => ok(job_result_json(&job)),
        Err(response) => response,
    }
}

fn job_permission(state: &AppState, principal: &Principal, action: Action) -> bool {
    // Host processes are a human operator capability. In auth-enabled deployments they require
    // a browser session plus the explicit run permission; a PAT or service token is insufficient.
    let human_session = principal.kind == PrincipalKind::Session;
    let permission = !state.auth.is_enabled()
        || state.auth.allows(principal, Permission::new(Resource::Runs, action));
    let admin_submission = action != Action::Create
        || principal.has_role(Role::Admin)
        || principal.has_role(Role::Owner);
    human_session && permission && admin_submission
}

fn job_authorization_error(principal: &Principal) -> Response {
    let status = if principal.kind == PrincipalKind::Anonymous { StatusCode::UNAUTHORIZED } else { StatusCode::FORBIDDEN };
    (status, Json(json!({"error":"an authenticated operator session with job permission is required"}))).into_response()
}

fn valid_job_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
}

/// Tokenize the UI's command field as literal argv. Shell expansion and control operators are
/// intentionally rejected so this endpoint never silently turns into a shell interpreter.
fn parse_job_command(command: &str) -> Result<(String, Vec<String>), String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut started = false;
    let mut chars = command.chars().peekable();
    while let Some(ch) = chars.next() {
        if escaped {
            word.push(ch);
            escaped = false;
            started = true;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            if chars.peek().is_some_and(|next| next.is_whitespace() || *next == '"' || *next == '\'' || *next == '\\') {
                escaped = true;
                started = true;
                continue;
            }
            word.push(ch);
            started = true;
            continue;
        }
        if let Some(active) = quote {
            if ch == active { quote = None; } else { word.push(ch); }
            started = true;
            continue;
        }
        match ch {
            '\'' | '"' => { quote = Some(ch); started = true; }
            c if c.is_whitespace() => {
                if started { words.push(std::mem::take(&mut word)); started = false; }
            }
            ';' | '&' | '|' | '<' | '>' | '`' | '$' | '\n' | '\r' => {
                return Err("shell operators, substitutions, and line breaks are not supported; submit one executable and literal arguments".into());
            }
            _ => { word.push(ch); started = true; }
        }
    }
    if escaped { return Err("command ends with an incomplete escape".into()); }
    if quote.is_some() { return Err("command contains an unterminated quote".into()); }
    if started { words.push(word); }
    if words.is_empty() { return Err("command must contain an executable".into()); }
    if words.len() > 101 { return Err("command may contain at most 100 arguments".into()); }
    let program = words.remove(0);
    if program.is_empty() { return Err("executable name must not be empty".into()); }
    Ok((program, words))
}

fn job_result_json(record: &phoenix_storage::LedgerRecord) -> Value {
    let body = &record.body;
    json!({
        "job_id": record.record_id,
        "status": record.state,
        "exit_code": body.get("exit_code").cloned().unwrap_or(json!(0)),
        "stdout": body.get("stdout").cloned().unwrap_or(json!("")),
        "stderr": body.get("stderr").cloned().unwrap_or(json!("")),
        "execution_seconds": body.get("execution_seconds").cloned().unwrap_or(json!(0.0)),
        "artifacts": body.get("artifacts").cloned().unwrap_or(json!([])),
        "error": body.get("error").cloned().unwrap_or(Value::Null),
        "started_at": body.get("started_at").cloned().unwrap_or(Value::Null),
        "completed_at": body.get("completed_at").cloned().unwrap_or(Value::Null),
        "metadata": {"title":body.get("title").cloned().unwrap_or(json!("Background job")),"priority":body.get("priority").cloned().unwrap_or(json!("normal")),"tags":body.get("tags").cloned().unwrap_or(json!([]))},
    })
}

async fn run_background_job(
    tools: ToolRegistry,
    ledger: std::sync::Arc<dyn phoenix_storage::CapabilityLedger>,
    job_id: String,
    owner_id: String,
    program: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    working_dir: Option<String>,
    timeout_seconds: u64,
    cancellation: CancellationToken,
) {
    let started = Instant::now();
    if cancellation.is_cancelled() { return; }
    let Some(mut record) = ledger.get(BACKGROUND_JOB, &job_id).await.ok().flatten() else { return; };
    if record.state != "queued" || cancellation.is_cancelled() { return; }
    record.body["started_at"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
    let Ok((mut record, _)) = ledger.put_and_append_event(BACKGROUND_JOB, &job_id, "running", record.body, Some(record.version), "job_started", json!({"at":crate::routes::iso_now()})).await else { return; };
    let mut arguments = json!({"program":program,"args":args,"yield_time_ms":1000,"max_output_tokens":8192,"tty":false});
    if let Some(cwd) = working_dir { arguments["cwd"] = json!(cwd); }
    if !env.is_empty() { arguments["env"] = json!(env); }
    let initial = tools.invoke(ToolInvocation::new(format!("job:{job_id}:start"), "exec_command", arguments)
        .with_origin(Origin::Product)
        .with_owner_id(Some(owner_id.clone()))
        .with_approval(ApprovalState::ApprovedOnce)
        // The start-only call returns the managed session handle immediately. Keep this short
        // operation alive through process registration so cancellation can terminate by ID.
        .with_cancellation(CancellationToken::new())
        .with_environment_overrides(env.clone())
        .with_process_start_only(true)).await;
    let (output, _) = initial.into_parts();
    let mut stdout = redact_job_environment(&extract_exec_text(&output.content), &env);
    let mut stderr = String::new();
    if output.is_error { stderr.push_str(&stdout); stdout.clear(); }
    truncate_job_output(&mut stdout, 800_000);
    truncate_job_output(&mut stderr, 800_000usize.saturating_sub(stdout.len()));
    let mut body = record.body.clone();
    body["stdout"] = json!(stdout);
    body["stderr"] = json!(stderr);
    if let Some(session_id) = output.structured.as_ref().and_then(|value| value.get("session_id")).and_then(Value::as_u64) {
        body["session_id"] = json!(session_id);
    }
    let mut exit_code = output.structured.as_ref().and_then(|value| value.get("exit_code")).and_then(Value::as_i64);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_seconds);
    let mut terminal_state = if output.is_error || exit_code.is_some_and(|code| code != 0) { "failed" } else { "completed" };
    while let Some(session_id) = body.get("session_id").and_then(Value::as_u64).and_then(|value| u32::try_from(value).ok()) {
        if cancellation.is_cancelled() {
            let _ = tools.terminate_exec_session(session_id).await;
            terminal_state = "cancelled";
            break;
        }
        let poll = tokio::select! {
            _ = cancellation.cancelled() => { let _ = tools.terminate_exec_session(session_id).await; terminal_state = "cancelled"; break; }
            _ = tokio::time::sleep_until(deadline) => { let _ = tools.terminate_exec_session(session_id).await; terminal_state = "timed_out"; break; }
            outcome = tools.invoke(ToolInvocation::new(format!("job:{job_id}:poll"), "write_stdin", json!({"session_id":session_id,"chars":"","yield_time_ms":1000,"max_output_tokens":8192}))
                .with_origin(Origin::Product).with_owner_id(Some(owner_id.clone())).with_approval(ApprovalState::ApprovedOnce).with_cancellation(cancellation.clone())) => outcome.into_parts().0,
        };
        let chunk = redact_job_environment(&extract_exec_text(&poll.content), &env);
        if poll.is_error { stderr.push_str(&chunk); } else { stdout.push_str(&chunk); }
        truncate_job_output(&mut stdout, 800_000);
        truncate_job_output(&mut stderr, 800_000usize.saturating_sub(stdout.len()));
        let structured = poll.structured.unwrap_or(Value::Null);
        exit_code = structured.get("exit_code").and_then(Value::as_i64).or(exit_code);
        let session_alive = structured.get("session_id").and_then(Value::as_u64).is_some();
        if !session_alive {
            terminal_state = if poll.is_error || exit_code.is_some_and(|code| code != 0) { "failed" } else { "completed" };
            let _ = body.as_object_mut().map(|object| object.remove("session_id"));
        }
        body["stdout"] = json!(stdout);
        body["stderr"] = json!(stderr);
        body["exit_code"] = exit_code.map_or(Value::Null, |code| json!(code));
        let next_state = if session_alive { "running" } else { terminal_state };
        match ledger.put_and_append_event(BACKGROUND_JOB, &job_id, next_state, body, Some(record.version), "job_output", json!({"stdout_bytes":stdout.len(),"stderr_bytes":stderr.len(),"terminal":!session_alive})).await {
            Ok((updated, _)) => record = updated,
            Err(error) => {
                if session_alive { let _ = tools.terminate_exec_session(session_id).await; }
                tracing::error!(job_id, %error, "could not persist background job output; active process was terminated");
                return;
            }
        }
        body = record.body.clone();
        if !session_alive { break; }
    }
    if cancellation.is_cancelled() { terminal_state = "cancelled"; }
    if matches!(terminal_state, "failed" | "timed_out") && exit_code.is_none() {
        exit_code = Some(-1);
    }
    body["stdout"] = json!(stdout);
    body["stderr"] = json!(stderr);
    body["exit_code"] = exit_code.map_or(Value::Null, |code| json!(code));
    body["execution_seconds"] = json!(started.elapsed().as_secs_f64());
    body["completed_at"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
    if terminal_state == "failed" && body.get("error").is_none_or(Value::is_null) {
        body["error"] = json!(if stderr.is_empty() { "command exited unsuccessfully" } else { stderr.as_str() });
    }
    if let Err(error) = ledger.put_and_append_event(BACKGROUND_JOB, &job_id, terminal_state, body, Some(record.version), "job_finished", json!({"status":terminal_state,"exit_code":exit_code,"execution_seconds":started.elapsed().as_secs_f64()})).await {
        tracing::error!(job_id, %error, "could not persist terminal background job state");
    }
}

fn extract_exec_text(content: &str) -> String {
    content.split_once("Output:\n").map(|(_, output)| output.to_owned()).unwrap_or_else(|| content.to_owned())
}

fn redact_job_environment(output: &str, env: &BTreeMap<String, String>) -> String {
    env.values().filter(|value| !value.is_empty()).fold(output.to_owned(), |text, secret| {
        text.replace(secret, "[REDACTED]")
    })
}

fn truncate_job_output(output: &mut String, max_bytes: usize) {
    if output.len() <= max_bytes { return; }
    let mut boundary = max_bytes.min(output.len());
    while !output.is_char_boundary(boundary) { boundary -= 1; }
    output.truncate(boundary);
}

#[cfg(test)]
mod background_job_tests {
    use super::{parse_job_command, redact_job_environment, truncate_job_output, valid_job_env_name};
    use std::collections::BTreeMap;

    #[test]
    fn command_parser_preserves_quoted_arguments_without_shell_expansion() {
        let (program, args) = parse_job_command("cargo test --package 'phoenix-api'").unwrap();
        assert_eq!(program, "cargo");
        assert_eq!(args, ["test", "--package", "phoenix-api"]);
        assert!(parse_job_command("echo $(whoami)").is_err());
        assert!(parse_job_command("echo hello && whoami").is_err());
    }

    #[test]
    fn environment_names_are_bounded_identifiers_and_values_are_redacted() {
        assert!(valid_job_env_name("CI_TOKEN"));
        assert!(!valid_job_env_name("9INVALID"));
        assert!(!valid_job_env_name("PATH=other"));
        let env = BTreeMap::from([("CI_TOKEN".to_owned(), "secret-value".to_owned())]);
        assert_eq!(redact_job_environment("printed secret-value", &env), "printed [REDACTED]");
    }

    #[test]
    fn output_limit_never_splits_a_utf8_character() {
        let mut output = "ééé".to_owned();
        truncate_job_output(&mut output, 3);
        assert_eq!(output, "é");
    }
}

async fn job_logs(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    if !job_permission(&state, &principal, Action::Read) { return job_authorization_error(&principal); }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, BACKGROUND_JOB, &job_id).await {
        Ok(job) => ok(json!({
            "job_id": job_id,
            "status": job.state,
            "exit_code": job.body.get("exit_code").cloned().unwrap_or(json!(0)),
            "stdout": job.body.get("stdout").cloned().unwrap_or(json!("")),
            "stderr": job.body.get("stderr").cloned().unwrap_or(json!("")),
            "execution_seconds": job.body.get("execution_seconds").cloned().unwrap_or(json!(0.0)),
        })),
        Err(response) => response,
    }
}
async fn read_archive(
    State(state): State<AppState>,
    principal: Principal,
    Path((thread_id, run_id)): Path<(String, String)>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let id = format!("{thread_id}:{run_id}");
    match ledger.get(ARTIFACT_ARCHIVE, &id).await {
        Ok(Some(record)) => ok(json!({
            "thread_id": thread_id,
            "run_id": run_id,
            "state": record.state,
            "archive": record_json(&record),
        })),
        Ok(None) => ok(json!({
            "thread_id": thread_id,
            "run_id": run_id,
            "state": "not_archived",
            "archive": Value::Null,
        })),
        Err(error) => map_error(error),
    }
}
