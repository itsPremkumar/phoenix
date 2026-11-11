//! Remaining operator surfaces the shared frontend calls.
//!
//! Every route here is durable, owner-scoped and journalled through the capability
//! ledger, except where a stronger existing contract is available and used instead:
//!
//! * run cancellation delegates to [`phoenix_storage_surrealdb::RunRepository::request_run_cancellation`],
//!   so the run lifecycle stays authoritative (the ledger only records the intent);
//! * native goal contracts read through the owner-scoped goal-contract repository when a
//!   `goal_id` is given; Alpha-style objective contracts use the SurrealDB capability ledger.
//!
//! Where a surface is *state-only* - it records and advances operator state but does not
//! run a model - the response says so (`"executor"`, `"state_only": true`) and the parity
//! document lists it as such. None of these routes fabricate results.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::StreamExt;
use serde_json::{json, Value};

use phoenix_security::identity::Principal;
use phoenix_security::identity::{Action, Permission, PrincipalKind, Resource, Role};
use phoenix_tools::{ApprovalState, Origin, ToolInvocation, ToolRegistry};
use tokio_util::sync::CancellationToken;

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, map_error, mcp_ledger_for,
    mutate, new_id, not_found, ok, record_json, required_str, unavailable,
    validate_credential_reference,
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
        .route("/api/jobs", get(list_jobs).post(create_job))
        .route("/api/jobs/{job_id}/cancel", post(cancel_job))
        .route("/api/missions", get(list_missions).post(create_mission))
        .route("/api/mcp/config", get(mcp_config))
        .route(
            "/api/mcp/config/servers",
            get(list_mcp_servers).post(add_mcp_server),
        )
        .route("/api/mods/commands", get(list_mod_commands))
        .route("/api/mods/holds/{scope}/{target}", post(place_mod_hold))
        .route("/api/evolution/ledger", get(evolution_ledger))
        .route("/api/goals/contracts", get(goal_contracts))
        .route(
            "/api/groups/{name}/runs",
            get(group_runs).post(create_group_run),
        )
        .route("/api/groups/{name}/runs/{run_id}", get(get_group_run))
        .route(
            "/api/groups/by-project/{project_id}",
            post(link_group_to_project),
        )
        .route("/api/groups/{name}/merge", post(merge_group))
        .route("/api/jobs/{job_id}", get(get_job))
        .route("/api/jobs/{job_id}/logs", get(job_logs))
        .route(
            "/api/groups/{name}/runs/{run_id}/cancel",
            post(cancel_group_run),
        )
        .route(
            "/api/intelligence/control-plane",
            get(intelligence_control_plane),
        )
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
        // `/api/supervision/anomalies` comes from `routes/supervision.rs`, which
        // is mounted as a whole module. Registering it here as well made the
        // router panic at startup on a duplicate method route.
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
        && !state
            .auth
            .allows(&principal, Permission::new(Resource::Bots, Action::Admin))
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
        Some(
            phoenix_core::workforce::BotState::Active | phoenix_core::workforce::BotState::Sleeping
        )
    ) {
        return crate::api_error(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            format!("recipient bot `{}` is not dispatchable", recipient.name),
        );
    }
    if recipient.paused_at.is_some() {
        return crate::api_error(
            axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "recipient bot `{}` is paused and cannot accept a handoff",
                recipient.name
            ),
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
        "reported": true,
        "reason": Value::Null,
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "active_runs_by_bot": serde_json::Map::<String, Value>::new(),
        "counts": {
            "active_runs": 0,
            "attributed_runs": 0,
            "unattributed_runs": 0,
            "bots_working": rows.len(),
        },
        "working": rows,
        "count": rows.len(),
        "source": "capability ledger (open handoffs and task routings)",
    }))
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
    let requested_status = params
        .get("status")
        .or(params.get("state"))
        .map(|value| value.to_ascii_lowercase());
    let status = requested_status.as_deref().filter(|value| {
        matches!(
            *value,
            "queued" | "running" | "completed" | "failed" | "timed_out" | "cancelled"
        )
    });
    match ledger.list(BACKGROUND_JOB, status, 500).await {
        Ok(jobs) => {
            let tag = params.get("tag").map(String::as_str);
            let rows: Vec<Value> = jobs
                .iter()
                .filter(|job| {
                    tag.is_none_or(|tag| {
                        job.body
                            .get("tags")
                            .and_then(Value::as_array)
                            .is_some_and(|tags| {
                                tags.iter().any(|value| value.as_str() == Some(tag))
                            })
                    })
                })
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
        Some(Value::String(command)) if command.len() <= 16 * 1024 => {
            match parse_job_command(command) {
                Ok((program, args)) => (program, args, json!(command)),
                Err(message) => return bad(message),
            }
        }
        Some(Value::String(_)) => return bad("command exceeds 16 KiB"),
        Some(Value::Array(values)) if !values.is_empty() && values.len() <= 101 => {
            let Some(words) = values.iter().map(Value::as_str).collect::<Option<Vec<_>>>() else {
                return bad("command array must contain only strings");
            };
            if words
                .iter()
                .any(|word| word.is_empty() || word.len() > 16 * 1024 || word.contains('\0'))
            {
                return bad("command array entries must be non-empty, contain no NUL, and stay within 16 KiB");
            }
            (
                words[0].to_owned(),
                words[1..].iter().map(|word| (*word).to_owned()).collect(),
                json!(words),
            )
        }
        Some(Value::Array(_)) => return bad("command array must contain 1 to 101 entries"),
        _ => {
            return bad(
                "`command` must be a command string or a non-empty array of literal arguments",
            )
        }
    };
    let env = match body.get("env") {
        None => BTreeMap::new(),
        Some(Value::Object(values)) if values.len() <= 64 => {
            let mut env = BTreeMap::new();
            let mut total_bytes = 0usize;
            for (key, value) in values {
                let Some(value) = value.as_str() else {
                    return bad("job env values must be strings");
                };
                if !valid_job_env_name(key) || value.len() > 16 * 1024 || value.contains('\0') {
                    return bad("job env names must be valid identifiers and values must be NUL-free and at most 16 KiB");
                }
                total_bytes = total_bytes
                    .saturating_add(key.len())
                    .saturating_add(value.len());
                if total_bytes > 128 * 1024 {
                    return bad("job environment exceeds 128 KiB");
                }
                env.insert(key.clone(), value.to_owned());
            }
            env
        }
        Some(Value::Object(_)) => return bad("job environment may contain at most 64 variables"),
        Some(_) => return bad("env must be an object mapping variable names to strings"),
    };
    let tags = match body.get("tags") {
        None => json!([]),
        Some(Value::Array(tags))
            if tags.len() <= 32
                && tags.iter().all(|tag| {
                    tag.as_str()
                        .is_some_and(|tag| !tag.trim().is_empty() && tag.len() <= 128)
                }) =>
        {
            json!(tags)
        }
        Some(_) => {
            return bad(
                "tags must be an array of at most 32 non-empty strings (128 characters each)",
            )
        }
    };
    let working_dir = match body.get("working_dir") {
        None | Some(Value::Null) => None,
        Some(Value::String(path)) if !path.trim().is_empty() && path.len() <= 1024 => {
            Some(path.clone())
        }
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
            Some(seconds) if seconds.is_finite() && (1.0..=3600.0).contains(&seconds) => {
                seconds.ceil() as u64
            }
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
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "host jobs require security.allow_shell=true and a non-empty tools.shell_allowlist",
        );
    }
    let queue_permit = match state
        .background_job_queue_admission
        .clone()
        .try_acquire_owned()
    {
        Ok(permit) => permit,
        Err(_) => {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "5")],
                Json(json!({"error":"background job queue is full"})),
            )
                .into_response()
        }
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
    match ledger
        .put_and_append_event(
            BACKGROUND_JOB,
            &id,
            "queued",
            record,
            Some(0),
            "job_queued",
            json!({"priority":priority}),
        )
        .await
    {
        Ok((record, _)) => {
            let cancellation = CancellationToken::new();
            if let Ok(mut active) = state.background_job_cancellations.lock() {
                active.insert(id.clone(), cancellation.clone());
            } else {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({"error":"job cancellation registry is unavailable"})),
                )
                    .into_response();
            }
            let worker_ledger = ledger.clone();
            let worker_tools = state.tools.clone();
            let worker_id = id.clone();
            let owner_id = principal.id.to_string();
            let execution_dispatcher = state.background_job_dispatcher.clone();
            let worker_priority = priority.clone();
            let cancellation_registry = state.background_job_cancellations.clone();
            let worker_program = record.body["program"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let worker_args = record.body["args"].as_array().cloned().unwrap_or_default();
            let worker_args = worker_args
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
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
                run_background_job(
                    worker_tools,
                    worker_ledger,
                    worker_id.clone(),
                    owner_id,
                    worker_program,
                    worker_args,
                    worker_env,
                    working_dir,
                    timeout_seconds,
                    cancellation,
                )
                .await;
                remove_job_cancellation(&cancellation_registry, &worker_id);
                drop(execution_permit);
            });
            ok(
                json!({"status":"queued","job_id":id,"title":title,"priority":priority,"timeout_seconds":timeout_seconds}),
            )
        }
        Err(error) => map_error(error),
    }
}

fn remove_job_cancellation(
    registry: &std::sync::Arc<
        std::sync::Mutex<std::collections::HashMap<String, CancellationToken>>,
    >,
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
    if matches!(
        job.state.as_str(),
        "cancelled" | "completed" | "failed" | "timed_out"
    ) {
        return not_found(format!("job `{job_id}` not found or already finished"));
    }
    let session_id = job
        .body
        .get("session_id")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok());
    if let Ok(active) = state.background_job_cancellations.lock() {
        if let Some(token) = active.get(&job_id) {
            token.cancel();
        }
    }
    if let Some(session_id) = session_id {
        let _ = state.tools.terminate_exec_session(session_id).await;
    }
    let mut current = job;
    for _ in 0..3 {
        let mut body = current.body.clone();
        body["completed_at"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
        match ledger
            .put_and_append_event(
                BACKGROUND_JOB,
                &job_id,
                "cancelled",
                body,
                Some(current.version),
                "job_cancelled",
                json!({"requested_at":crate::routes::iso_now()}),
            )
            .await
        {
            Ok((_updated, _)) => return ok(json!({"status":"cancelled","job_id":job_id})),
            Err(error) if error.to_string().contains("version_conflict") => {
                match ledger.get(BACKGROUND_JOB, &job_id).await {
                    Ok(Some(latest))
                        if !matches!(
                            latest.state.as_str(),
                            "cancelled" | "completed" | "failed" | "timed_out"
                        ) =>
                    {
                        current = latest
                    }
                    Ok(Some(_latest)) => {
                        return not_found(format!("job `{job_id}` not found or already finished"))
                    }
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
    let ledger = match mcp_ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let servers = match ledger.list(MCP_SERVER, None, 200).await {
        Ok(servers) => servers,
        Err(error) => return map_error(error),
    };
    let rows: Vec<Value> = servers.iter().map(record_json).collect();
    let mut mcp_servers = serde_json::Map::new();
    for record in &servers {
        let mut config = record.body.clone();
        // The React client expects the name in the object key and reads `enabled`,
        // `command`, `url` and optional `description` from each value.
        if let Some(fields) = config.as_object_mut() {
            fields.remove("name");
            fields.remove("updated_at");
        }
        mcp_servers.insert(record.record_id.clone(), config);
    }
    ok(json!({
        "mcp_servers": mcp_servers,
        "config": {
            "servers": rows,
            "count": rows.len(),
        },
        "note": "server definitions are stored in the capability ledger; transport credentials are not stored here",
    }))
}

async fn list_mcp_servers(State(state): State<AppState>, principal: Principal) -> Response {
    let ledger = match mcp_ledger_for(&state, &principal) {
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
    let ledger = match mcp_ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    // The current frontend sends `{ mcp_servers: { [name]: { command, args } } }`.
    // Keep accepting the older flat `{ name, command, ... }` API shape too.
    let (name, config) = if let Some(servers) = body.get("mcp_servers").and_then(Value::as_object) {
        if servers.len() != 1 {
            return bad("`mcp_servers` must contain exactly one server for this endpoint");
        }
        let (name, config) = servers.iter().next().expect("length checked above");
        let Some(config) = config.as_object() else {
            return bad("each `mcp_servers` entry must be an object");
        };
        (name.trim().to_owned(), Value::Object(config.clone()))
    } else {
        let name = match required_str(&body, "name") {
            Ok(name) => name,
            Err(response) => return response,
        };
        (name, body.clone())
    };
    if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return bad("MCP server name must be 1–128 characters and contain no control characters");
    }
    if let Some(command) = config.get("command") {
        if !command.is_null()
            && command
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none()
        {
            return bad("`command` must be a non-empty string when provided");
        }
    }
    if let Some(args) = config.get("args") {
        let Some(args) = args.as_array() else {
            return bad("`args` must be an array of strings");
        };
        if args.len() > 128 || args.iter().any(|arg| arg.as_str().is_none()) {
            return bad("`args` must contain at most 128 string values");
        }
    }
    if let Some(enabled) = config.get("enabled") {
        if !enabled.is_boolean() {
            return bad("`enabled` must be a boolean");
        }
    }
    if config.get("api_key").is_some()
        || config.get("token").is_some()
        || config.get("secret").is_some()
        || config.get("password").is_some()
        || config.get("access_token").is_some()
    {
        return bad(
            "do not send credentials here; submit them through /api/credentials/submit and reference the credential id",
        );
    }
    if let Some(credential_ref) = config.get("credential_ref").and_then(Value::as_str) {
        if let Err(response) = validate_credential_reference(&ledger, credential_ref).await {
            return response;
        }
    }
    // The record id is the server name: `PUT /api/mcp/config/server` and
    // `DELETE /api/mcp/config/servers/{name}` address servers by name, so a generated
    // id here would make both of them 404 on a server this route had just created.
    match ledger.get(MCP_SERVER, &name).await {
        Ok(Some(_)) => return conflict(format!("an MCP server named `{name}` already exists")),
        Ok(None) => {}
        Err(error) => return map_error(error),
    }
    let record = json!({
        "name": name,
        "transport": config.get("transport").cloned().unwrap_or(json!("stdio")),
        "command": config.get("command").cloned().unwrap_or(Value::Null),
        "args": config.get("args").cloned().unwrap_or_else(|| json!([])),
        "url": config.get("url").cloned().unwrap_or(Value::Null),
        "description": config.get("description").cloned().unwrap_or(Value::Null),
        "credential_ref": config.get("credential_ref").cloned().unwrap_or(Value::Null),
        "enabled": config.get("enabled").cloned().unwrap_or(json!(true)),
        "updated_at": crate::routes::iso_now(),
        "created_at": crate::routes::iso_now(),
    });
    match ledger
        .put(MCP_SERVER, &name, "configured", record, Some(0))
        .await
    {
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
    let reason = body
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or("operator hold")
        .to_owned();
    let id = new_id("hold");
    let record = json!({
        "scope": scope,
        "target": target,
        "reason": reason,
        "placed_at": crate::routes::iso_now(),
    });
    match ledger.put(MOD_HOLD, &id, "held", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(
                &ledger,
                MOD_HOLD,
                &id,
                "hold_placed",
                json!({"scope": scope, "target": target}),
            )
            .await;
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
        phoenix_security::identity::Action::Read,
    ) {
        return response;
    }
    if let Some(goal_id) = params.get("goal_id") {
        let repository = match state.goal_contract_repository.as_ref() {
            Some(repository) => {
                repository.scoped_to(&crate::memory_owner_for_principal(&principal))
            }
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
            let _ = journal(
                &ledger,
                GROUP_RUN,
                &run_id,
                "group_run_cancelled",
                json!({"group": name}),
            )
            .await;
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
    let catalog = match state.config.model_catalog() {
        Ok(catalog) => catalog,
        Err(error) => return crate::api_error(StatusCode::SERVICE_UNAVAILABLE, error),
    };
    let saved = match ledger.list("model_provider", None, 200).await {
        Ok(providers) => providers,
        Err(error) => return map_error(error),
    };
    let mut rows = Vec::with_capacity(catalog.len() + saved.len());
    for entry in catalog {
        let persisted = saved.iter().find(|record| {
            record.body.get("provider").and_then(Value::as_str) == Some(entry.id.as_str())
        });
        let runtime = state
            .config
            .providers
            .iter()
            .find(|provider| provider.id == entry.id);
        let saved_api_key_env =
            persisted.and_then(|record| record.body.get("api_key_env").and_then(Value::as_str));
        let _api_key_env = saved_api_key_env.or(entry.key_env.as_deref());
        let env_key = saved_api_key_env
            .and_then(|name| std::env::var(name).ok())
            .or_else(|| {
                entry
                    .key_env
                    .as_deref()
                    .and_then(|name| std::env::var(name).ok())
            })
            .filter(|value| !value.trim().is_empty());
        let runtime_key = runtime
            .map(|provider| provider.api_key.expose())
            .filter(|value| !value.trim().is_empty());
        let configured = if let Some(record) = persisted {
            let saved_configured = record
                .body
                .get("configured")
                .and_then(Value::as_bool)
                .unwrap_or(record.state != "removed");
            saved_configured
                && (record
                    .body
                    .get("api_key_env")
                    .and_then(Value::as_str)
                    .is_none()
                    || env_key.is_some())
        } else {
            entry.category == "keyless_free"
                || env_key.is_some()
                || runtime.is_some_and(|provider| {
                    provider.enabled
                        && (provider.api_key.is_empty() && entry.key_env.is_none()
                            || !provider.api_key.is_empty())
                })
        };
        let masked_key = env_key
            .as_deref()
            .map(mask_provider_secret)
            .or_else(|| runtime_key.map(mask_provider_secret))
            .or_else(|| {
                persisted.and_then(|record| {
                    record
                        .body
                        .get("masked_key")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
            });
        let base_url = persisted
            .and_then(|record| {
                record
                    .body
                    .get("base_url")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .or_else(|| {
                runtime
                    .map(|provider| provider.base_url.clone())
                    .filter(|url| !url.is_empty())
            })
            .or_else(|| entry.base_url.clone());
        let kind = persisted
            .and_then(|record| {
                record
                    .body
                    .get("kind")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .or_else(|| {
                runtime.map(|provider| {
                    if provider.kind == phoenix_core::ProviderKind::Ollama {
                        "local"
                    } else {
                        "remote"
                    }
                    .to_owned()
                })
            })
            .unwrap_or_else(|| {
                if entry.id == "custom" {
                    "local".into()
                } else {
                    "remote".into()
                }
            });
        let mut default_models: Vec<Value> = entry
            .models
            .iter()
            .map(|model| {
                json!({
                    "id": model.id,
                    "name": model.name,
                    "model_id": model.model_id,
                    "supports_thinking": model.supports_thinking,
                    "description": model.description,
                })
            })
            .collect();
        for model in state
            .config
            .models
            .iter()
            .filter(|model| model.provider == entry.id)
        {
            if !default_models.iter().any(|item| {
                item.get("model_id").and_then(Value::as_str) == Some(model.model.as_str())
                    || item.get("id").and_then(Value::as_str) == Some(model.id.as_str())
            }) {
                default_models.push(json!({
                    "id": model.id,
                    "name": if model.display_name.trim().is_empty() { &model.id } else { &model.display_name },
                    "model_id": model.model,
                    "supports_thinking": model.supports_thinking,
                    "description": Value::Null,
                }));
            }
        }
        if let Some(record) = persisted {
            for model_id in record
                .body
                .get("models")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !default_models
                    .iter()
                    .any(|model| model.get("model_id").and_then(Value::as_str) == Some(model_id))
                {
                    default_models.push(json!({
                        "id": if entry.id == "custom" { model_id.to_owned() } else { format!("{}:{model_id}", entry.id) },
                        "name": if record.body.get("model_id").and_then(Value::as_str) == Some(model_id) {
                            record.body.get("display_name").and_then(Value::as_str).unwrap_or(model_id)
                        } else {
                            model_id
                        },
                        "model_id": model_id,
                        "supports_thinking": false,
                        "description": Value::Null,
                    }));
                }
            }
        }
        rows.push(json!({
            "id": entry.id,
            "name": entry.name,
            "category": entry.category,
            "key_env": entry.key_env,
            "configured": configured,
            "runtime_applied": runtime.is_some_and(|provider| provider.enabled),
            "masked_key": masked_key,
            "portal_url": entry.portal_url,
            "free_tier_note": entry.free_tier_note,
            "base_url": base_url,
            "kind": kind,
            "api_key_env": persisted.and_then(|record| record.body.get("api_key_env").cloned()).unwrap_or(Value::Null),
            "header_names": persisted
                .and_then(|record| record.body.get("header_names").cloned())
                .unwrap_or_else(|| {
                    let mut names = runtime
                        .map(|provider| provider.headers.keys().cloned().collect::<Vec<_>>())
                        .unwrap_or_default();
                    names.sort();
                    json!(names)
                }),
            "default_models": default_models,
        }));
    }
    // Snapshot the catalog's provider ids before the loop: the loop body pushes
    // into `rows`, so the filter cannot borrow it for the whole iteration.
    let catalog_provider_ids: std::collections::BTreeSet<String> = rows
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    for record in saved.iter().filter(|record| {
        record
            .body
            .get("configured")
            .and_then(Value::as_bool)
            .unwrap_or(record.state != "removed")
            && record
                .body
                .get("provider")
                .and_then(Value::as_str)
                .is_none_or(|provider| !catalog_provider_ids.contains(provider))
    }) {
        let provider = record
            .body
            .get("provider")
            .and_then(Value::as_str)
            .unwrap_or(&record.record_id);
        let default_models: Vec<Value> = record
            .body
            .get("models")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|model_id| json!({
                "id": if provider == "custom" { model_id.to_owned() } else { format!("{provider}:{model_id}") },
                "name": if record.body.get("model_id").and_then(Value::as_str) == Some(model_id) {
                    record.body.get("display_name").and_then(Value::as_str).unwrap_or(model_id)
                } else {
                    model_id
                },
                "model_id": model_id,
                "supports_thinking": false,
                "description": Value::Null,
            }))
            .collect();
        rows.push(json!({
            "id": provider,
            "name": record.body.get("display_name").and_then(Value::as_str).unwrap_or(provider),
            "category": "custom",
            "key_env": Value::Null,
            "configured": record.body.get("configured").and_then(Value::as_bool).unwrap_or(record.state != "removed")
                && record.body.get("api_key_env").and_then(Value::as_str)
                    .is_none_or(|name| std::env::var(name).is_ok_and(|value| !value.trim().is_empty())),
            "runtime_applied": state.config.providers.iter().any(|configured| configured.id == provider && configured.enabled),
            "masked_key": record.body.get("api_key_env").and_then(Value::as_str)
                .and_then(|name| std::env::var(name).ok())
                .filter(|value| !value.trim().is_empty())
                .map(|value| Value::String(mask_provider_secret(&value)))
                .or_else(|| record.body.get("masked_key").cloned()).unwrap_or(Value::Null),
            "portal_url": "",
            "free_tier_note": "Custom provider configuration",
            "base_url": record.body.get("base_url").cloned().unwrap_or(Value::Null),
            "kind": record.body.get("kind").cloned().unwrap_or(json!("remote")),
            "api_key_env": record.body.get("api_key_env").cloned().unwrap_or(Value::Null),
            "header_names": record.body.get("header_names").cloned().unwrap_or_else(|| json!([])),
            "default_models": default_models,
        }));
    }
    ok(json!(rows))
}

fn mask_provider_secret(secret: &str) -> String {
    let suffix: String = secret
        .chars()
        .rev()
        .take(4)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("****{suffix}")
}

/// Normalize Alpha-compatible extra provider headers before encryption or runtime use.
/// Header values are treated as secrets because gateways commonly put credentials in them.
pub(crate) fn validate_provider_headers(
    value: &Value,
) -> Result<std::collections::HashMap<String, String>, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "headers must be an object of header name -> value".to_owned())?;
    if object.len() > 32 {
        return Err("headers may contain at most 32 entries".into());
    }
    let forbidden = [
        "host",
        "content-length",
        "transfer-encoding",
        "connection",
        "proxy-authorization",
        "proxy-connection",
        "upgrade",
        "keep-alive",
        "te",
        "trailer",
    ];
    let mut normalized = std::collections::HashMap::with_capacity(object.len());
    let mut total_bytes = 0usize;
    for (raw_name, raw_value) in object {
        let name = raw_name.trim();
        if name.is_empty() || name.len() > 256 {
            return Err("header names must contain between 1 and 256 bytes".into());
        }
        let header_name = axum::http::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| format!("header name `{name}` is invalid"))?;
        let lower_name = header_name.as_str();
        if forbidden.contains(&lower_name) {
            return Err(format!(
                "header `{name}` is not allowed on a model endpoint"
            ));
        }
        let header_value = match raw_value {
            Value::String(value) => value.trim().to_owned(),
            Value::Number(value) => value.to_string(),
            _ => {
                return Err(format!(
                    "header `{name}` must have a string or numeric value"
                ))
            }
        };
        if header_value.len() > 8 * 1024 {
            return Err(format!("header `{name}` exceeds the 8192-byte value limit"));
        }
        axum::http::HeaderValue::from_bytes(header_value.as_bytes())
            .map_err(|_| format!("header `{name}` contains invalid control characters"))?;
        total_bytes = total_bytes
            .saturating_add(lower_name.len())
            .saturating_add(header_value.len());
        if total_bytes > 32 * 1024 {
            return Err("all provider headers combined may not exceed 32768 bytes".into());
        }
        if normalized
            .insert(lower_name.to_owned(), header_value)
            .is_some()
        {
            return Err(format!("header `{name}` duplicates another header name"));
        }
    }
    Ok(normalized)
}

fn valid_env_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn should_clear_provider_api_key(
    body: &Value,
    has_env_replacement: bool,
    has_vault_replacement: bool,
) -> bool {
    body.get("api_key").is_some_and(Value::is_null)
        && !has_env_replacement
        && !has_vault_replacement
}

async fn configure_provider(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    if !state.auth.allows(
        &principal,
        Permission::new(Resource::Providers, Action::Admin),
    ) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "provider administration permission is required",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let Some(object) = body.as_object() else {
        return bad("provider configuration must be a JSON object");
    };
    const ALLOWED: &[&str] = &[
        "provider",
        "api_key",
        "api_key_env",
        "credential_ref",
        "headers",
        "base_url",
        "model_id",
        "display_name",
        "remove",
        "kind",
    ];
    if let Some(field) = object
        .keys()
        .find(|field| !ALLOWED.contains(&field.as_str()))
    {
        return bad(format!(
            "unsupported provider configuration field `{field}`"
        ));
    }
    let provider = match required_str(&body, "provider") {
        Ok(provider) => provider.trim().to_ascii_lowercase(),
        Err(response) => return response,
    };
    if provider.len() > 64
        || !provider.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_' | b'.')
        })
    {
        return bad(
            "provider must be 1-64 lowercase ASCII letters, digits, dot, dash or underscore",
        );
    }
    let api_key = match body.get("api_key") {
        None | Some(Value::Null) => None,
        Some(Value::String(key)) if !key.trim().is_empty() && key.len() <= 65_536 => {
            Some(key.as_str())
        }
        Some(Value::String(_)) => return bad("api_key must be non-empty and at most 65536 bytes"),
        Some(_) => return bad("api_key must be a string"),
    };
    let api_key_env = match body.get("api_key_env") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) if name.trim().len() <= 256 && valid_env_name(name.trim()) => {
            let name = name.trim();
            match std::env::var(name) {
                Ok(value) if !value.trim().is_empty() => {}
                _ => {
                    return bad(format!(
                        "api_key_env `{name}` is not set to a non-empty value"
                    ))
                }
            }
            Some(name)
        }
        Some(Value::String(_)) => {
            return bad("api_key_env must be a valid environment variable name")
        }
        Some(_) => return bad("api_key_env must be a string"),
    };
    let supplied_ref = match body.get("credential_ref") {
        None | Some(Value::Null) => None,
        Some(Value::String(reference)) if !reference.trim().is_empty() => Some(reference.as_str()),
        Some(_) => return bad("credential_ref must be a non-empty string"),
    };
    // The shared frontend explicitly uses `api_key: null` to clear a saved key.
    // Distinguish that intent from an omitted field so endpoint-only updates can
    // continue preserving credentials when they do not mention the key.
    let clear_api_key =
        should_clear_provider_api_key(&body, api_key_env.is_some(), supplied_ref.is_some());
    if [
        api_key.is_some(),
        api_key_env.is_some(),
        supplied_ref.is_some(),
    ]
    .into_iter()
    .filter(|present| *present)
    .count()
        > 1
    {
        return bad("supply only one of api_key, api_key_env, or credential_ref");
    }
    let headers = match body.get("headers") {
        None | Some(Value::Null) => None,
        Some(value) => match validate_provider_headers(value) {
            Ok(headers) => Some(headers),
            Err(message) => return bad(message),
        },
    };
    let remove = match body.get("remove") {
        None => false,
        Some(Value::Bool(remove)) => *remove,
        Some(_) => return bad("remove must be a boolean"),
    };
    if remove
        && (api_key.is_some()
            || api_key_env.is_some()
            || supplied_ref.is_some()
            || headers.is_some())
    {
        return bad("remove requests cannot include credentials or headers");
    }
    let credential_ref = if let Some(reference) = supplied_ref {
        if !reference.starts_with("credref_") || reference.trim() != reference {
            return bad(
                "provider credential_ref must be an exact Phoenix credential-vault reference",
            );
        }
        if let Err(response) = validate_credential_reference(&ledger, reference).await {
            return response;
        }
        match ledger.get("credential_vault", reference).await {
            Ok(Some(record))
                if record.body.get("provider").and_then(Value::as_str)
                    == Some(provider.as_str())
                    && record.body.get("name").and_then(Value::as_str) == Some("api_key") => {}
            Ok(Some(_)) => {
                return bad("credential_ref must name this provider's api_key vault entry")
            }
            Ok(None) => return not_found(format!("credential reference `{reference}`")),
            Err(error) => return map_error(error),
        }
        Some(reference.to_owned())
    } else {
        None
    };
    let kind = match body.get("kind") {
        None if provider == "custom" => "local",
        None => "remote",
        Some(Value::String(kind)) if matches!(kind.as_str(), "remote" | "local") => kind.as_str(),
        Some(_) => return bad("kind must be either `remote` or `local`"),
    };
    let base_url = match body.get("base_url") {
        None | Some(Value::Null) => None,
        Some(Value::String(url)) => match validate_provider_base_url(url, kind == "local").await {
            Ok(url) => Some(url),
            Err(message) => return bad(message),
        },
        Some(_) => return bad("base_url must be a string"),
    };
    let model_id = match body.get("model_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(model)) if !model.trim().is_empty() && model.len() <= 256 => {
            Some(model.trim())
        }
        Some(_) => return bad("model_id must be a non-empty string of at most 256 bytes"),
    };
    let display_name = match body.get("display_name") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) if !name.trim().is_empty() && name.len() <= 128 => {
            Some(name.trim())
        }
        Some(_) => return bad("display_name must be a non-empty string of at most 128 bytes"),
    };
    let remove_model_only = remove && model_id.is_some();
    let id = provider.clone();
    let existing = match ledger.get("model_provider", &id).await {
        Ok(existing) => existing,
        Err(error) => return map_error(error),
    };
    let version = existing.as_ref().map(|record| record.version);
    let mut models = existing
        .as_ref()
        .and_then(|record| record.body.get("models"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if remove_model_only {
        models.retain(|model| model.as_str() != model_id);
    } else if let Some(model_id) = model_id {
        if !models.iter().any(|model| model.as_str() == Some(model_id)) {
            if models.len() >= 256 {
                return bad("a provider may have at most 256 configured models");
            }
            models.push(json!(model_id));
        }
    }
    if models.len() > 256
        || models.iter().any(|model| {
            model
                .as_str()
                .is_none_or(|value| value.trim().is_empty() || value.len() > 256)
        })
    {
        return bad(
            "stored provider model metadata is invalid; repair or remove the invalid entry first",
        );
    }
    // Persist secrets only after every request field and the resulting model set
    // have passed validation, avoiding orphaned vault entries on rejected writes.
    let credential_ref = if let Some(key) = api_key {
        match crate::routes::operations::store_credential_secret(
            &ledger,
            &crate::memory_owner_for_principal(&principal),
            &provider,
            "api_key",
            key,
        )
        .await
        {
            Ok(reference) => Some(reference),
            Err(response) => return response,
        }
    } else {
        credential_ref
    };
    let headers_ref = if let Some(headers) = headers.as_ref().filter(|headers| !headers.is_empty())
    {
        let serialized = match serde_json::to_string(headers) {
            Ok(serialized) => serialized,
            Err(error) => {
                return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
            }
        };
        match crate::routes::operations::store_credential_secret(
            &ledger,
            &crate::memory_owner_for_principal(&principal),
            &provider,
            "endpoint_headers",
            &serialized,
        )
        .await
        {
            Ok(reference) => Some(reference),
            Err(response) => return response,
        }
    } else {
        None
    };
    let whole_provider_removed = remove && !remove_model_only;
    let configured = !whole_provider_removed;
    let record_body = json!({
        "provider": provider,
        "base_url": base_url.or_else(|| existing.as_ref().and_then(|record| record.body.get("base_url").and_then(Value::as_str).map(str::to_owned))),
        "models": models,
        "model_id": if remove_model_only {
            Value::Null
        } else {
            model_id
                .map(|model_id| json!(model_id))
                .or_else(|| existing.as_ref().and_then(|record| record.body.get("model_id").cloned()))
                .unwrap_or(Value::Null)
        },
        "display_name": display_name.map(str::to_owned).or_else(|| existing.as_ref().and_then(|record| record.body.get("display_name").and_then(Value::as_str).map(str::to_owned))),
        "kind": kind,
        "credential_ref": if whole_provider_removed || api_key_env.is_some() || clear_api_key { Value::Null } else { credential_ref.map(Value::String).or_else(|| existing.as_ref().and_then(|record| record.body.get("credential_ref").cloned())).unwrap_or(Value::Null) },
        "api_key_env": if whole_provider_removed || api_key.is_some() || supplied_ref.is_some() || clear_api_key { Value::Null } else { api_key_env.map(str::to_owned).map(Value::String).or_else(|| existing.as_ref().and_then(|record| record.body.get("api_key_env").cloned())).unwrap_or(Value::Null) },
        "masked_key": if whole_provider_removed || clear_api_key { Value::Null } else { api_key.map(mask_provider_secret).map(Value::String).or_else(|| api_key_env.and_then(|name| std::env::var(name).ok()).map(|value| mask_provider_secret(&value)).map(Value::String)).or_else(|| existing.as_ref().and_then(|record| record.body.get("masked_key").cloned())).unwrap_or(Value::Null) },
        "headers_ref": if whole_provider_removed { Value::Null } else { headers_ref.map(Value::String).or_else(|| existing.as_ref().and_then(|record| record.body.get("headers_ref").cloned())).unwrap_or(Value::Null) },
        "header_names": if whole_provider_removed { json!([]) } else if let Some(headers) = headers.as_ref().filter(|headers| !headers.is_empty()) {
            let mut names = headers.keys().cloned().collect::<Vec<_>>();
            names.sort();
            json!(names)
        } else { existing.as_ref().and_then(|record| record.body.get("header_names").cloned()).unwrap_or_else(|| json!([])) },
        "configured": configured,
        "configured_at": crate::routes::iso_now(),
    });
    match ledger
        .put_and_append_event(
            "model_provider",
            &id,
            if whole_provider_removed { "removed" } else { "configured" },
            record_body,
            version,
            if whole_provider_removed { "provider_removed" } else if remove_model_only { "provider_model_removed" } else { "provider_configured" },
            json!({
                "provider": provider,
                "credential_reference_updated": !remove && (api_key.is_some() || supplied_ref.is_some() || api_key_env.is_some() || clear_api_key),
                "headers_updated": !remove && headers.as_ref().is_some_and(|headers| !headers.is_empty()),
            }),
        )
        .await
    {
        Ok((record, _)) => ok(json!({
            "success": true,
            "provider": provider,
            "configured": configured,
            "credential_ref": if whole_provider_removed { Value::Null } else { record.body.get("credential_ref").cloned().unwrap_or(Value::Null) },
            "api_key_env": if whole_provider_removed { Value::Null } else { record.body.get("api_key_env").cloned().unwrap_or(Value::Null) },
            "masked_key": if whole_provider_removed { Value::Null } else { record.body.get("masked_key").cloned().unwrap_or(Value::Null) },
            "header_names": if whole_provider_removed { json!([]) } else { record.body.get("header_names").cloned().unwrap_or_else(|| json!([])) },
            "runtime_applied": false,
            "message": if whole_provider_removed { "Provider configuration was marked inactive in saved state." } else if remove_model_only { "The model was removed from the saved provider configuration." } else { "Provider configuration was saved. Owner-scoped models can be used per run when the matching provider is enabled in Phoenix runtime configuration." },
            "configuration": record_json(&record),
        })),
        Err(error) => map_error(error),
    }
}

async fn validate_provider_base_url(value: &str, allow_local: bool) -> Result<String, String> {
    if value.trim() != value
        || value.is_empty()
        || value.len() > 2048
        || value.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err("base_url must be a trimmed HTTP(S) URL of at most 2048 bytes".into());
    }
    let parsed = url::Url::parse(value).map_err(|_| "base_url is not a valid URL".to_owned())?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || parsed.host_str().is_some_and(|host| host.ends_with('.'))
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err(
            "base_url must use HTTP(S), include a host, and omit credentials, query, and fragment"
                .into(),
        );
    }
    let host = parsed
        .host_str()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let loopback = host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if loopback && allow_local {
        return Ok(value.to_owned());
    }
    let egress = phoenix_security::EgressPolicy {
        allow_http: false,
        ..phoenix_security::EgressPolicy::default()
    };
    egress
        .check_url(&parsed)
        .map_err(|error| format!("provider base_url refused by egress policy: {error}"))?;
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "base_url must specify a valid HTTP(S) port".to_owned())?;
    let resolved = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| "provider base_url host could not be resolved".to_owned())?
        .map(|address| address.ip())
        .collect::<Vec<_>>();
    if resolved.is_empty() {
        return Err("provider base_url host resolved to no addresses".into());
    }
    validate_provider_resolved_addresses(&host, &resolved)?;
    Ok(value.to_owned())
}

/// Revalidate a stored endpoint immediately before constructing an adapter, and return the
/// exact DNS answers that the adapter must pin. This closes the save-to-use DNS rebinding gap.
pub(crate) async fn resolve_provider_runtime_addresses(
    value: &str,
    allow_local: bool,
) -> Result<(String, Vec<std::net::SocketAddr>), String> {
    let value = validate_provider_base_url(value, allow_local).await?;
    let parsed = url::Url::parse(&value).map_err(|_| "provider base_url is invalid".to_owned())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "provider base_url has no host".to_owned())?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let loopback = host == "localhost"
        || host.ends_with(".localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "provider base_url has no valid port".to_owned())?;
    let mut addresses = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|_| "provider base_url host could not be resolved".to_owned())?
        .collect::<Vec<_>>();
    addresses.sort_unstable();
    addresses.dedup();
    if addresses.is_empty() || addresses.len() > 64 {
        return Err("provider base_url resolved to an invalid number of addresses".into());
    }
    let ips = addresses
        .iter()
        .map(std::net::SocketAddr::ip)
        .collect::<Vec<_>>();
    if loopback && allow_local {
        if ips.iter().any(|ip| !ip.is_loopback()) {
            return Err("local provider base_url resolved outside loopback".into());
        }
    } else {
        validate_provider_resolved_addresses(&host, &ips)?;
    }
    Ok((host, addresses))
}

fn validate_provider_resolved_addresses(host: &str, addresses: &[IpAddr]) -> Result<(), String> {
    if addresses.is_empty() {
        return Err("provider base_url host resolved to no addresses".into());
    }
    phoenix_security::EgressPolicy::default()
        .check_resolved(host, addresses)
        .map_err(|error| format!("provider base_url refused by egress policy: {error}"))
}

async fn credentials_storage(State(state): State<AppState>, principal: Principal) -> Response {
    if let Err(response) = ledger_for(&state, &principal) {
        return response;
    }
    ok(json!({
        "storage": "surrealdb-aes-256-gcm",
        "migrated": false,
        "encryption_ready": std::env::var_os("PHOENIX_CREDENTIAL_KEY").is_some(),
        "returns_secrets": false,
        "detail": "Provider credentials are encrypted with AES-256-GCM and stored in the owner-scoped SurrealDB vault. PHOENIX_CREDENTIAL_KEY must be configured before a credential can be stored. Phoenix never returns secret values; provider configuration returns only a masked hint and credential reference.",
    }))
}

pub(super) async fn free_probe(
    State(state): State<AppState>,
    principal: Principal,
    body: Option<Json<Value>>,
) -> Response {
    if !state.auth.allows(
        &principal,
        Permission::new(Resource::Providers, Action::Admin),
    ) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "provider administration permission is required to probe providers",
        );
    }
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let body = body.map(|Json(value)| value).unwrap_or_else(|| json!({}));
    if body
        .as_object()
        .is_none_or(|object| object.keys().any(|key| key != "provider"))
    {
        return bad("only the optional `provider` field is accepted");
    }
    let provider = match body.get("provider") {
        None => "all",
        Some(Value::String(provider)) => provider,
        Some(_) => return bad("`provider` must be a string when supplied"),
    }
    .trim()
    .to_owned();
    if provider.is_empty() || provider.len() > 128 {
        return bad("`provider` must be `all` or a configured provider id of at most 128 bytes");
    }
    let configured = match state.config.resolve_providers() {
        Ok(providers) => providers,
        Err(error) => return crate::api_error(StatusCode::SERVICE_UNAVAILABLE, error),
    };
    let candidates = configured
        .into_iter()
        .filter(|candidate| {
            candidate.enabled
                && candidate.api_key.is_empty()
                && (provider == "all" || candidate.id == provider)
        })
        .collect::<Vec<_>>();
    if provider != "all" && candidates.is_empty() {
        return bad("the requested provider is not an enabled keyless provider");
    }
    if candidates.len() > 32 {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "keyless provider probe is limited to 32 configured providers per request",
        );
    }

    let mut probes = serde_json::Map::new();
    let mut available_models = Vec::new();
    let mut errors = Vec::new();
    let agent = state.agent.clone();
    // Owned ids: the probe futures must not borrow the candidate list, or the
    // closure stops being general enough for `buffer_unordered`.
    let probe_ids: Vec<String> = candidates
        .iter()
        .map(|candidate| candidate.id.clone())
        .collect();
    let probe_results = futures_util::stream::iter(probe_ids)
        .map(|provider_id| {
            let agent = agent.clone();
            async move {
                let discovery = tokio::time::timeout(
                    Duration::from_secs(10),
                    agent.discover_provider_models_for(&provider_id),
                )
                .await;
                (provider_id, discovery)
            }
        })
        .buffer_unordered(8)
        .collect::<Vec<_>>()
        .await;
    for (provider_id, result) in probe_results {
        let discovery = match result {
            Ok(discovery) => discovery,
            Err(_) => {
                let message = "provider catalog request timed out after 10 seconds";
                errors.push(format!("{provider_id}: {message}"));
                probes.insert(
                    provider_id,
                    json!({"ok": false, "model_count": 0, "error": message}),
                );
                continue;
            }
        };
        match discovery {
            Some(discovery) => {
                let model_count = discovery.models.len();
                let models = discovery
                    .models
                    .into_iter()
                    .filter(|model| !model.id.is_empty() && model.id.len() <= 256)
                    .take(100)
                    .collect::<Vec<_>>();
                if discovery.ok {
                    available_models.extend(
                        models
                            .iter()
                            .map(|model| json!({"id": model.id, "provider": provider_id})),
                    );
                } else if let Some(error) = discovery.error.as_ref() {
                    errors.push(format!("{provider_id}: {error}"));
                }
                probes.insert(
                    provider_id,
                    json!({
                        "ok": discovery.ok,
                        "model_count": model_count,
                        "included_model_count": models.len(),
                        "truncated": model_count > models.len(),
                        "error": discovery.error,
                    }),
                );
            }
            None => {
                let message = "provider is configured but absent from the active model router";
                errors.push(format!("{provider_id}: {message}"));
                probes.insert(
                    provider_id,
                    json!({"ok": false, "model_count": 0, "error": message}),
                );
            }
        }
    }
    if candidates.is_empty() {
        errors.push("no enabled keyless providers are configured".to_owned());
    }
    let sync_ok = !candidates.is_empty() && errors.is_empty();
    let sync_error = (!errors.is_empty()).then(|| errors.join("; "));
    let checked_at = crate::routes::iso_now();
    let providers = probes
        .iter()
        .map(|(name, probe)| {
            let models = available_models
                .iter()
                .filter(|model| model.get("provider").and_then(Value::as_str) == Some(name))
                .filter_map(|model| model.get("id").and_then(Value::as_str))
                .take(25)
                .map(|id| json!({"id": id, "source": "live_discovery"}))
                .collect::<Vec<_>>();
            let model_count = probe
                .get("model_count")
                .and_then(Value::as_u64)
                .unwrap_or(models.len() as u64);
            json!({
                "name": name,
                "healthy": Value::Null,
                "eligible": false,
                "discovery_ok": probe.get("ok").cloned().unwrap_or(Value::Null),
                "discovery_error": probe.get("error").cloned().unwrap_or(Value::Null),
                "last_checked": checked_at,
                "last_success": Value::Null,
                "last_error": Value::Null,
                "consecutive_failures": Value::Null,
                "cooldown_until": Value::Null,
                "latency_ms": Value::Null,
                "model_count": model_count,
                "models": models,
                "models_truncated": model_count > 25,
                "source_labels": ["live_discovery"],
            })
        })
        .collect::<Vec<_>>();
    let catalog = json!({
        "source": "phoenix-configured-keyless-providers",
        "updated_at": checked_at,
        "refreshed_at": checked_at,
        "ttl_seconds": 300,
        "selection_method": "Catalog discovery only; Phoenix does not infer chat health or route free-model calls through this catalog.",
        "health_values": "true=observed chat success, false=observed chat failure, null=not measured",
        "providers": providers,
        "eligible_candidates": [],
        "disclaimer": "Keyless provider discovery is not a promise of free pricing or availability. Do not send secrets to anonymous endpoints.",
    });
    let id = new_id("probe");
    let record = json!({
        "provider": provider,
        "state": if sync_ok { "completed" } else { "partial" },
        "probes": probes,
        "synced_models_count": available_models.len(),
        "available_models": available_models,
        "sync_ok": sync_ok,
        "sync_error": sync_error,
        "at": checked_at,
        "catalog": catalog,
    });
    match ledger
        .put_and_append_event(
            "model_free_probe",
            &id,
            if sync_ok { "completed" } else { "partial" },
            record,
            Some(0),
            "probe_completed",
            json!({"provider": provider, "sync_ok": sync_ok}),
        )
        .await
    {
        Ok((record, _event)) => {
            // The probe is a discovery pass, so its outcomes feed the same
            // durable router state the free chat router and the sync worker
            // read. A failed probe is inconclusive there: it never proves the
            // chat path is dead.
            let outcomes: Vec<(String, bool, Vec<String>, Option<String>)> = probes
                .iter()
                .map(|(name, probe)| {
                    let models = available_models
                        .iter()
                        .filter(|model| {
                            model.get("provider").and_then(Value::as_str) == Some(name.as_str())
                        })
                        .filter_map(|model| {
                            model.get("id").and_then(Value::as_str).map(str::to_owned)
                        })
                        .collect();
                    (
                        name.clone(),
                        probe.get("ok").and_then(Value::as_bool).unwrap_or(false),
                        models,
                        probe
                            .get("error")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    )
                })
                .collect();
            let router_warning = super::free_router::absorb_discovery(&ledger, &outcomes)
                .await
                .err()
                .map(|response| {
                    format!(
                        "router state update failed with HTTP {}",
                        response.status().as_u16()
                    )
                });
            ok(json!({
                "request_id": id,
                "state": if sync_ok { "completed" } else { "partial" },
                "probes": probes,
                "sync_ok": sync_ok,
                "sync_error": sync_error,
                "synced_models_count": available_models.len(),
                "available_models": available_models,
                "catalog": catalog,
                "providers": providers,
                "eligible_candidates": [],
                "refreshed_at": checked_at,
                "updated_at": checked_at,
                "record": record_json(&record),
                "router_warning": router_warning,
            }))
        }
        Err(error) => map_error(error),
    }
}

async fn local_health(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Response {
    if !state.auth.allows(
        &principal,
        Permission::new(Resource::Providers, Action::Read),
    ) {
        return crate::api_error(
            StatusCode::FORBIDDEN,
            "provider read permission is required",
        );
    }
    if query.keys().any(|key| key != "base_url") {
        return bad("only the `base_url` query parameter is accepted");
    }
    let base_url = query
        .get("base_url")
        .map(String::as_str)
        .unwrap_or("http://127.0.0.1:11434/v1");
    let health = probe_loopback_model_endpoint(base_url).await;
    ok(json!({
        "base_url": health.0,
        "reachable": health.1,
        "models": health.2,
        "reason": health.3,
    }))
}

/// Probe only an explicitly supplied loopback endpoint. Redirects and environment proxies are
/// disabled so this diagnostic cannot be used to reach arbitrary network services.
async fn probe_loopback_model_endpoint(base_url: &str) -> (String, bool, Vec<String>, String) {
    let normalized = match normalized_loopback_models_url(base_url) {
        Ok(url) => url,
        // Do not echo a rejected value: it may contain credentials or query secrets.
        Err(reason) => return (String::new(), false, Vec::new(), reason),
    };
    let display_url = normalized.to_string();
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return (
                display_url,
                false,
                Vec::new(),
                format!("could not configure local probe client: {error}"),
            );
        }
    };
    let response = match client.get(normalized).send().await {
        Ok(response) => response,
        Err(error) => {
            let (message, _) = phoenix_core::redact(&error.to_string());
            return (
                display_url,
                false,
                Vec::new(),
                format!("endpoint unreachable: {message}"),
            );
        }
    };
    if !response.status().is_success() {
        return (
            display_url,
            false,
            Vec::new(),
            format!("endpoint HTTP {}", response.status()),
        );
    }
    if response
        .content_length()
        .is_some_and(|length| length > 1024 * 1024)
    {
        return (
            display_url,
            false,
            Vec::new(),
            "endpoint response exceeds the 1 MiB limit".into(),
        );
    }
    let mut response = response;
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if bytes.len().saturating_add(chunk.len()) <= 1024 * 1024 => {
                bytes.extend_from_slice(&chunk);
            }
            Ok(Some(_)) => {
                return (
                    display_url,
                    false,
                    Vec::new(),
                    "endpoint response exceeds the 1 MiB limit".into(),
                );
            }
            Ok(None) => break,
            Err(error) => {
                let (message, _) = phoenix_core::redact(&error.to_string());
                return (
                    display_url,
                    false,
                    Vec::new(),
                    format!("could not read endpoint response: {message}"),
                );
            }
        }
    }
    let payload: Value = match serde_json::from_slice(&bytes) {
        Ok(payload) => payload,
        Err(_) => {
            return (
                display_url,
                false,
                Vec::new(),
                "endpoint returned invalid model-catalog JSON".into(),
            );
        }
    };
    let models = payload
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("id").and_then(Value::as_str))
        .filter(|id| !id.is_empty() && id.len() <= 256)
        .take(500)
        .map(str::to_owned)
        .collect();
    (display_url, true, models, String::new())
}

fn normalized_loopback_models_url(base_url: &str) -> Result<url::Url, String> {
    if base_url.trim() != base_url || base_url.len() > 2048 {
        return Err("base_url must be trimmed and at most 2048 bytes".into());
    }
    let mut url =
        url::Url::parse(base_url).map_err(|_| "base_url is not a valid URL".to_owned())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "base_url must be an HTTP(S) URL without credentials, query, or fragment".into(),
        );
    }
    let Some(host) = url.host_str() else {
        return Err("base_url must include a loopback host".into());
    };
    let normalized_host = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host);
    let host_allowed = if normalized_host.eq_ignore_ascii_case("localhost")
        || normalized_host.to_ascii_lowercase().ends_with(".localhost")
    {
        true
    } else {
        normalized_host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
    };
    if !host_allowed {
        return Err("refused: only loopback model endpoints may be probed".into());
    }
    let path = format!("{}/models", url.path().trim_end_matches('/'));
    url.set_path(&path);
    Ok(url)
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
            return ok(
                json!({"thread_id": thread_id, "run_id": run_id, "state": "archived", "changed": false}),
            );
        }
    }
    let version = existing.as_ref().map(|record| record.version);
    match ledger
        .put(ARTIFACT_ARCHIVE, &id, "archived", record, version)
        .await
    {
        Ok(record) => {
            let _ = journal(
                &ledger,
                ARTIFACT_ARCHIVE,
                &id,
                "artifacts_archived",
                json!({"thread_id": record.body["thread_id"], "run_id": record.body["run_id"]}),
            )
            .await;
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
            let _ = journal(
                &ledger,
                GROUP_RUN,
                &id,
                "group_run_created",
                json!({"group": name}),
            )
            .await;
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
            let _ = journal(
                &ledger,
                LINK,
                &id,
                "group_linked",
                json!({"project_id": record.body["project_id"]}),
            )
            .await;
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
    let present: std::collections::BTreeSet<String> = target_members
        .into_iter()
        .map(|member| member.bot_name)
        .collect();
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
            let _ = journal(
                &ledger,
                MERGE,
                &id,
                "group_merged",
                json!({"source": name, "target": into, "moved": moved.len()}),
            )
            .await;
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
    if !job_permission(&state, &principal, Action::Read) {
        return job_authorization_error(&principal);
    }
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
    // A single-operator installation has no session to hold: there the local operator *is* the
    // human, and without this the whole jobs surface answered 403 on a default install while
    // every other route worked from the same principal.
    let human_session = principal.kind == PrincipalKind::Session
        || (!state.auth.is_enabled() && principal.kind == PrincipalKind::Service);
    let permission = !state.auth.is_enabled()
        || state
            .auth
            .allows(principal, Permission::new(Resource::Runs, action));
    let admin_submission = action != Action::Create
        || principal.has_role(Role::Admin)
        || principal.has_role(Role::Owner);
    human_session && permission && admin_submission
}

fn job_authorization_error(principal: &Principal) -> Response {
    let status = if principal.kind == PrincipalKind::Anonymous {
        StatusCode::UNAUTHORIZED
    } else {
        StatusCode::FORBIDDEN
    };
    (
        status,
        Json(json!({"error":"an authenticated operator session with job permission is required"})),
    )
        .into_response()
}

fn valid_job_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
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
            if chars.peek().is_some_and(|next| {
                next.is_whitespace() || *next == '"' || *next == '\'' || *next == '\\'
            }) {
                escaped = true;
                started = true;
                continue;
            }
            word.push(ch);
            started = true;
            continue;
        }
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            } else {
                word.push(ch);
            }
            started = true;
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                started = true;
            }
            c if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            ';' | '&' | '|' | '<' | '>' | '`' | '$' | '\n' | '\r' => {
                return Err("shell operators, substitutions, and line breaks are not supported; submit one executable and literal arguments".into());
            }
            _ => {
                word.push(ch);
                started = true;
            }
        }
    }
    if escaped {
        return Err("command ends with an incomplete escape".into());
    }
    if quote.is_some() {
        return Err("command contains an unterminated quote".into());
    }
    if started {
        words.push(word);
    }
    if words.is_empty() {
        return Err("command must contain an executable".into());
    }
    if words.len() > 101 {
        return Err("command may contain at most 100 arguments".into());
    }
    let program = words.remove(0);
    if program.is_empty() {
        return Err("executable name must not be empty".into());
    }
    Ok((program, words))
}

fn job_result_json(record: &phoenix_storage_surrealdb::LedgerRecord) -> Value {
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
    ledger: std::sync::Arc<dyn phoenix_storage_surrealdb::CapabilityLedger>,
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
    if cancellation.is_cancelled() {
        return;
    }
    let Some(mut record) = ledger.get(BACKGROUND_JOB, &job_id).await.ok().flatten() else {
        return;
    };
    if record.state != "queued" || cancellation.is_cancelled() {
        return;
    }
    record.body["started_at"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
    let Ok((mut record, _)) = ledger
        .put_and_append_event(
            BACKGROUND_JOB,
            &job_id,
            "running",
            record.body,
            Some(record.version),
            "job_started",
            json!({"at":crate::routes::iso_now()}),
        )
        .await
    else {
        return;
    };
    let mut arguments = json!({"program":program,"args":args,"yield_time_ms":1000,"max_output_tokens":8192,"tty":false});
    if let Some(cwd) = working_dir {
        arguments["cwd"] = json!(cwd);
    }
    if !env.is_empty() {
        arguments["env"] = json!(env);
    }
    let initial = tools
        .invoke(
            ToolInvocation::new(format!("job:{job_id}:start"), "exec_command", arguments)
                .with_origin(Origin::Product)
                .with_owner_id(Some(owner_id.clone()))
                .with_approval(ApprovalState::ApprovedOnce)
                // The start-only call returns the managed session handle immediately. Keep this short
                // operation alive through process registration so cancellation can terminate by ID.
                .with_cancellation(CancellationToken::new())
                .with_environment_overrides(env.clone())
                .with_process_start_only(true),
        )
        .await;
    let (output, _) = initial.into_parts();
    let mut stdout = redact_job_environment(&extract_exec_text(&output.content), &env);
    let mut stderr = String::new();
    if output.is_error {
        stderr.push_str(&stdout);
        stdout.clear();
    }
    truncate_job_output(&mut stdout, 800_000);
    truncate_job_output(&mut stderr, 800_000usize.saturating_sub(stdout.len()));
    let mut body = record.body.clone();
    body["stdout"] = json!(stdout);
    body["stderr"] = json!(stderr);
    if let Some(session_id) = output
        .structured
        .as_ref()
        .and_then(|value| value.get("session_id"))
        .and_then(Value::as_u64)
    {
        body["session_id"] = json!(session_id);
    }
    let mut exit_code = output
        .structured
        .as_ref()
        .and_then(|value| value.get("exit_code"))
        .and_then(Value::as_i64);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_seconds);
    let mut terminal_state = if output.is_error || exit_code.is_some_and(|code| code != 0) {
        "failed"
    } else {
        "completed"
    };
    while let Some(session_id) = body
        .get("session_id")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
    {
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
        if poll.is_error {
            stderr.push_str(&chunk);
        } else {
            stdout.push_str(&chunk);
        }
        truncate_job_output(&mut stdout, 800_000);
        truncate_job_output(&mut stderr, 800_000usize.saturating_sub(stdout.len()));
        let structured = poll.structured.unwrap_or(Value::Null);
        exit_code = structured
            .get("exit_code")
            .and_then(Value::as_i64)
            .or(exit_code);
        let session_alive = structured
            .get("session_id")
            .and_then(Value::as_u64)
            .is_some();
        if !session_alive {
            terminal_state = if poll.is_error || exit_code.is_some_and(|code| code != 0) {
                "failed"
            } else {
                "completed"
            };
            let _ = body
                .as_object_mut()
                .map(|object| object.remove("session_id"));
        }
        body["stdout"] = json!(stdout);
        body["stderr"] = json!(stderr);
        body["exit_code"] = exit_code.map_or(Value::Null, |code| json!(code));
        let next_state = if session_alive {
            "running"
        } else {
            terminal_state
        };
        match ledger.put_and_append_event(BACKGROUND_JOB, &job_id, next_state, body, Some(record.version), "job_output", json!({"stdout_bytes":stdout.len(),"stderr_bytes":stderr.len(),"terminal":!session_alive})).await {
            Ok((updated, _)) => record = updated,
            Err(error) => {
                if session_alive { let _ = tools.terminate_exec_session(session_id).await; }
                tracing::error!(job_id, %error, "could not persist background job output; active process was terminated");
                return;
            }
        }
        body = record.body.clone();
        if !session_alive {
            break;
        }
    }
    if cancellation.is_cancelled() {
        terminal_state = "cancelled";
    }
    if matches!(terminal_state, "failed" | "timed_out") && exit_code.is_none() {
        exit_code = Some(-1);
    }
    body["stdout"] = json!(stdout);
    body["stderr"] = json!(stderr);
    body["exit_code"] = exit_code.map_or(Value::Null, |code| json!(code));
    body["execution_seconds"] = json!(started.elapsed().as_secs_f64());
    body["completed_at"] = json!(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
    if terminal_state == "failed" && body.get("error").is_none_or(Value::is_null) {
        body["error"] = json!(if stderr.is_empty() {
            "command exited unsuccessfully"
        } else {
            stderr.as_str()
        });
    }
    if let Err(error) = ledger.put_and_append_event(BACKGROUND_JOB, &job_id, terminal_state, body, Some(record.version), "job_finished", json!({"status":terminal_state,"exit_code":exit_code,"execution_seconds":started.elapsed().as_secs_f64()})).await {
        tracing::error!(job_id, %error, "could not persist terminal background job state");
    }
}

fn extract_exec_text(content: &str) -> String {
    content
        .split_once("Output:\n")
        .map(|(_, output)| output.to_owned())
        .unwrap_or_else(|| content.to_owned())
}

fn redact_job_environment(output: &str, env: &BTreeMap<String, String>) -> String {
    env.values()
        .filter(|value| !value.is_empty())
        .fold(output.to_owned(), |text, secret| {
            text.replace(secret, "[REDACTED]")
        })
}

fn truncate_job_output(output: &mut String, max_bytes: usize) {
    if output.len() <= max_bytes {
        return;
    }
    let mut boundary = max_bytes.min(output.len());
    while !output.is_char_boundary(boundary) {
        boundary -= 1;
    }
    output.truncate(boundary);
}

#[cfg(test)]
mod background_job_tests {
    use super::{
        normalized_loopback_models_url, parse_job_command, redact_job_environment,
        should_clear_provider_api_key, truncate_job_output, valid_job_env_name,
    };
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
        assert_eq!(
            redact_job_environment("printed secret-value", &env),
            "printed [REDACTED]"
        );
    }

    #[test]
    fn output_limit_never_splits_a_utf8_character() {
        let mut output = "ééé".to_owned();
        truncate_job_output(&mut output, 3);
        assert_eq!(output, "é");
    }

    #[test]
    fn local_model_probe_rejects_non_loopback_and_url_credentials() {
        assert_eq!(
            normalized_loopback_models_url("http://127.0.0.1:1234/v1")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:1234/v1/models"
        );
        assert_eq!(
            normalized_loopback_models_url("http://[::1]:1234/v1")
                .unwrap()
                .as_str(),
            "http://[::1]:1234/v1/models"
        );
        assert!(normalized_loopback_models_url("http://example.com/v1").is_err());
        assert!(normalized_loopback_models_url("http://user:pass@127.0.0.1/v1").is_err());
        assert!(normalized_loopback_models_url("http://127.0.0.1/v1?token=x").is_err());
    }

    #[tokio::test]
    async fn provider_endpoint_policy_allows_https_and_explicit_localhost_only() {
        assert!(
            super::validate_provider_base_url("http://127.0.0.1:11434/v1", true)
                .await
                .is_ok()
        );
        assert!(
            super::validate_provider_base_url("http://127.0.0.1:11434/v1", false)
                .await
                .is_err()
        );
        assert!(
            super::validate_provider_base_url("http://10.0.0.4/v1", true)
                .await
                .is_err()
        );
        assert!(
            super::validate_provider_base_url("https://169.254.169.254/latest", false)
                .await
                .is_err()
        );
        assert!(
            super::validate_provider_base_url("https://user:pass@api.example.com/v1", false)
                .await
                .is_err()
        );
        assert!(super::validate_provider_resolved_addresses(
            "api.example.com",
            &["8.8.8.8".parse().unwrap()]
        )
        .is_ok());
        assert!(super::validate_provider_resolved_addresses(
            "rebind.example",
            &["10.0.0.2".parse().unwrap()]
        )
        .is_err());
        assert!(super::validate_provider_resolved_addresses("empty.example", &[]).is_err());
    }

    #[test]
    fn provider_headers_are_normalized_bounded_and_reject_framing_controls() {
        let headers = super::validate_provider_headers(&serde_json::json!({
            "HTTP-Referer": "https://phoenix.example",
            "Authorization": "Bearer private-gateway-token",
        }))
        .unwrap();
        assert_eq!(
            headers.get("http-referer").map(String::as_str),
            Some("https://phoenix.example")
        );
        assert_eq!(
            headers.get("authorization").map(String::as_str),
            Some("Bearer private-gateway-token")
        );
        assert!(
            super::validate_provider_headers(&serde_json::json!({"Host": "internal"})).is_err()
        );
        assert!(super::validate_provider_headers(
            &serde_json::json!({"X-Title": "unsafe\r\nInjected: yes"})
        )
        .is_err());
        assert!(super::validate_provider_headers(&serde_json::json!({"X-Title": true})).is_err());
        assert!(super::valid_env_name("PHOENIX_PROVIDER_TOKEN"));
        assert!(!super::valid_env_name("9INVALID"));
        assert!(!super::valid_env_name("TOKEN=embedded"));
    }

    #[test]
    fn explicit_null_provider_key_clears_only_without_a_replacement() {
        assert!(should_clear_provider_api_key(
            &serde_json::json!({"api_key": null}),
            false,
            false
        ));
        assert!(!should_clear_provider_api_key(
            &serde_json::json!({}),
            false,
            false
        ));
        assert!(!should_clear_provider_api_key(
            &serde_json::json!({"api_key": null}),
            true,
            false
        ));
        assert!(!should_clear_provider_api_key(
            &serde_json::json!({"api_key": null}),
            false,
            true
        ));
    }
}

async fn job_logs(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    if !job_permission(&state, &principal, Action::Read) {
        return job_authorization_error(&principal);
    }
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
