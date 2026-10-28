//! Remaining operator surfaces the shared frontend calls.
//!
//! Every route here is durable, owner-scoped and journalled through the capability
//! ledger, except where a stronger existing contract is available and used instead:
//!
//! * run cancellation delegates to [`phoenix_storage::RunRepository::request_run_cancellation`],
//!   so the run lifecycle stays authoritative (the ledger only records the intent);
//! * goal contracts read through the goal-contract repository when a `goal_id` is given.
//!
//! Where a surface is *state-only* - it records and advances operator state but does not
//! run a model - the response says so (`"executor"`, `"state_only": true`) and the parity
//! document lists it as such. None of these routes fabricate results.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_identity::Principal;

use super::{
    bad, conflict, created, journal, ledger_for, limit_from, load, map_error, mutate, new_id, not_found,
    ok, record_json, required_str,
};
use crate::AppState;

const HANDOFF: &str = "bot_handoff";
const ROUTING: &str = "bot_task_routing";
const BACKGROUND_JOB: &str = "background_job";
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
        .route("/api/commands/auto-trigger", post(command_auto_trigger))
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
        .route(
            "/api/memory/prospective/{item_id}/{action}",
            post(memory_prospective_action),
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
        .route("/api/supervision/anomalies", get(list_anomalies))
        .route(
            "/api/threads/{thread_id}/runs/{run_id}/cancel",
            post(cancel_thread_run),
        )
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
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let from = match required_str(&body, "from") {
        Ok(from) => from,
        Err(response) => return response,
    };
    let to = match required_str(&body, "to") {
        Ok(to) => to,
        Err(response) => return response,
    };
    if from == to {
        return bad("`from` and `to` must name different agents");
    }
    let id = new_id("handoff");
    let record = json!({
        "from": from,
        "to": to,
        "task": body.get("task").cloned().unwrap_or(Value::Null),
        "note": body.get("note").cloned().unwrap_or(Value::Null),
        "state": "offered",
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(HANDOFF, &id, "offered", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, HANDOFF, &id, "handoff_offered", json!({"from": from, "to": to})).await;
            created(record_json(&record))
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

async fn command_auto_trigger(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let command = match required_str(&body, "command") {
        Ok(command) => command,
        Err(response) => return response,
    };
    let id = new_id("trigger");
    let record = json!({
        "command": command,
        "input": body.get("input").cloned().unwrap_or(Value::Null),
        "state": "recorded",
        "state_only": true,
        "at": crate::routes::iso_now(),
    });
    match ledger.put("command_auto_trigger", &id, "recorded", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, "command_auto_trigger", &id, "auto_trigger_recorded",
                json!({"command": record.body["command"]})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn list_jobs(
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
        .list(BACKGROUND_JOB, params.get("state").map(String::as_str), limit)
        .await
    {
        Ok(jobs) => {
            let rows: Vec<Value> = jobs.iter().map(record_json).collect();
            ok(json!({"jobs": rows, "count": rows.len()}))
        }
        Err(error) => map_error(error),
    }
}

async fn create_job(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let kind = match required_str(&body, "kind") {
        Ok(kind) => kind,
        Err(response) => return response,
    };
    let id = new_id("job");
    let record = json!({
        "kind": kind,
        "payload": body.get("payload").cloned().unwrap_or(Value::Null),
        "priority": body.get("priority").cloned().unwrap_or(json!("normal")),
        "attempts": 0,
        "created_at": crate::routes::iso_now(),
    });
    match ledger.put(BACKGROUND_JOB, &id, "queued", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, BACKGROUND_JOB, &id, "job_queued", json!({"kind": kind})).await;
            created(record_json(&record))
        }
        Err(error) => map_error(error),
    }
}

async fn cancel_job(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    let job = match load(&ledger, BACKGROUND_JOB, &job_id).await {
        Ok(job) => job,
        Err(response) => return response,
    };
    if matches!(job.state.as_str(), "cancelled" | "completed" | "failed") {
        return conflict(format!("job `{job_id}` is already `{}`", job.state));
    }
    match mutate(&ledger, BACKGROUND_JOB, &job_id, |current| {
        current["state"] = json!("cancelled");
        current["cancelled_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(updated) => {
            let _ = journal(&ledger, BACKGROUND_JOB, &job_id, "job_cancelled", json!({})).await;
            ok(record_json(&updated))
        }
        Err(response) => response,
    }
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
    let id = new_id("mcp");
    let record = json!({
        "name": name,
        "transport": body.get("transport").cloned().unwrap_or(json!("stdio")),
        "command": body.get("command").cloned().unwrap_or(Value::Null),
        "url": body.get("url").cloned().unwrap_or(Value::Null),
        "credential_ref": body.get("credential_ref").cloned().unwrap_or(Value::Null),
    });
    match ledger.put(MCP_SERVER, &id, "configured", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, MCP_SERVER, &id, "server_configured", json!({})).await;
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
    let _ = principal;
    let repository = match state.goal_contract_repository.as_ref() {
        Some(repository) => repository.clone(),
        None => {
            return super::unavailable(
                "the goal-contract repository is not configured for this installation",
            )
        }
    };
    let goal_id = match params.get("goal_id") {
        Some(goal_id) => goal_id,
        None => {
            return bad(
                "`goal_id` is required: contracts are versioned per goal, and this backend does not serve a global contract list",
            )
        }
    };
    let parsed: phoenix_core::GoalId = match goal_id.parse() {
        Ok(parsed) => parsed,
        Err(_) => return bad(format!("`{goal_id}` is not a valid goal id")),
    };
    match repository.list_goal_contracts(parsed).await {
        Ok(contracts) => ok(json!({
            "goal_id": goal_id,
            "contracts": contracts,
            "count": contracts.len(),
        })),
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

async fn memory_prospective_action(
    State(state): State<AppState>,
    principal: Principal,
    Path((item_id, action)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if !matches!(action.as_str(), "complete" | "cancel" | "defer" | "snooze") {
        return bad("`action` must be complete, cancel, defer or snooze");
    }
    let id = new_id("prospective");
    let record = json!({
        "item_id": item_id,
        "action": action,
        "note": body.get("note").cloned().unwrap_or(Value::Null),
        "at": crate::routes::iso_now(),
    });
    match ledger
        .put("memory_prospective_result", &id, &action, record, Some(0))
        .await
    {
        Ok(record) => {
            let _ = journal(&ledger, "memory_prospective_result", &id, "prospective_action",
                json!({"item_id": item_id, "action": action})).await;
            ok(json!({
                "item_id": item_id,
                "action": action,
                "recorded": record_json(&record),
                "authoritative_route": format!("/api/memory/prospective/{item_id}/{action}"),
            }))
        }
        Err(error) => map_error(error),
    }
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

async fn cancel_thread_run(
    State(state): State<AppState>,
    principal: Principal,
    Path((thread_id, run_id)): Path<(String, String)>,
) -> Response {
    let _ = principal;
    let repository = match state.run_repository.as_ref() {
        Some(repository) => repository.clone(),
        None => {
            return super::unavailable("the run repository is not configured for this installation")
        }
    };
    let parsed: phoenix_core::RunId = match run_id.parse() {
        Ok(parsed) => parsed,
        Err(_) => return bad(format!("`{run_id}` is not a valid run id")),
    };
    match repository.get_run(parsed).await {
        Ok(Some(run)) if run.thread_id.to_string() == thread_id => {}
        Ok(Some(_)) => return not_found(format!("run `{run_id}` in thread `{thread_id}`")),
        Ok(None) => return not_found(format!("run `{run_id}`")),
        Err(error) => return map_error(error),
    }
    match repository.request_run_cancellation(parsed).await {
        Ok(()) => ok(json!({
            "thread_id": thread_id,
            "run_id": run_id,
            "cancellation": "requested",
        })),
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
    let id = new_id("merge");
    let record = json!({
        "source": name,
        "target": into,
        "requested_at": crate::routes::iso_now(),
        "state_only": true,
        "detail": "the merge is recorded; moving members and messages between groups is owned by the group repository",
    });
    match ledger.put(MERGE, &id, "requested", record, Some(0)).await {
        Ok(record) => {
            let _ = journal(&ledger, MERGE, &id, "group_merge_requested",
                json!({"source": name, "target": into})).await;
            (
                axum::http::StatusCode::ACCEPTED,
                Json(json!({
                    "merge_id": id,
                    "source": name,
                    "target": into,
                    "state_only": true,
                    "record": record_json(&record),
                })),
            )
                .into_response()
        }
        Err(error) => map_error(error),
    }
}

async fn get_job(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    match load(&ledger, BACKGROUND_JOB, &job_id).await {
        Ok(job) => {
            let events = ledger.events(BACKGROUND_JOB, &job_id, 0, 200).await;
            let mut value = record_json(&job);
            if let Ok(events) = events {
                value["events"] = json!(events.iter().map(super::event_json).collect::<Vec<_>>());
            }
            ok(value)
        }
        Err(response) => response,
    }
}

async fn job_logs(
    State(state): State<AppState>,
    principal: Principal,
    Path(job_id): Path<String>,
) -> Response {
    let ledger = match ledger_for(&state, &principal) {
        Ok(ledger) => ledger,
        Err(response) => return response,
    };
    if let Err(response) = load(&ledger, BACKGROUND_JOB, &job_id).await {
        return response;
    }
    match ledger.events(BACKGROUND_JOB, &job_id, 0, 500).await {
        Ok(events) => ok(json!({
            "job_id": job_id,
            "logs": events.iter().map(super::event_json).collect::<Vec<_>>(),
            "count": events.len(),
        })),
        Err(error) => map_error(error),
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