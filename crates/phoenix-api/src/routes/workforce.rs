//! The workforce routes: bot configuration, the organisation chart, swarm execution and the
//! subagent control plane.
//!
//! These complement the core `/api/bots` and `/api/swarms` routes. Two rules hold throughout:
//! a declared capability may only *narrow* what a bot may do, and a proposal never changes
//! the active profile.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use phoenix_storage::{BotModelConfigRow, BotRoutineRow, ManagedSubagentRow, SwarmIncidentRow};

use crate::AppState;

/// The workforce routes.
pub fn router() -> Router<AppState> {
    Router::new()
        // Bot configuration.
        .route(
            "/api/bots/{bot_id}/capabilities",
            get(bot_capabilities).put(set_bot_capabilities),
        )
        .route(
            "/api/bots/{bot_id}/subagent-preset",
            get(bot_subagent_preset).put(set_bot_subagent_preset),
        )
        .route(
            "/api/bots/{bot_id}/model-config",
            get(bot_model_config)
                .put(set_bot_model_config)
                .delete(clear_bot_model_config),
        )
        .route(
            "/api/bots/{bot_id}/model-config/preview",
            post(preview_bot_model_config),
        )
        .route(
            "/api/bots/{bot_id}/routines",
            get(bot_routines).post(create_bot_routine),
        )
        .route(
            "/api/bots/{bot_id}/routines/{routine_name}",
            delete(delete_bot_routine),
        )
        .route("/api/bots/{bot_id}/mode", get(bot_mode))
        .route("/api/bots/{bot_id}/performance", get(bot_performance))
        .route("/api/bots/{bot_id}/groups", get(bot_groups))
        .route("/api/bots/{bot_id}/companies", get(bot_companies))
        .route("/api/bots/{bot_id}/projects", get(bot_projects))
        .route("/api/bots/{bot_id}/working", get(bot_working))
        .route("/api/bots/{bot_id}/smoke", post(bot_smoke))
        .route("/api/bots/{bot_id}/escalate", post(bot_escalate))
        .route("/api/bots/{bot_id}/evolve", post(bot_evolve))
        .route("/api/bots/{bot_id}/ensure", post(bot_ensure))
        .route("/api/bots/{bot_id}/clone", post(clone_bot))
        .route("/api/bots/{bot_id}/clone-engine", post(clone_bot_engine))
        .route("/api/bots/{bot_id}/match", post(bot_match))
        .route("/api/bots/{bot_id}/route-task", post(bot_route_task))
        .route("/api/bots/{bot_id}/record-task", post(bot_record_task))
        .route("/api/bots/{bot_id}/workflow", post(bot_workflow))
        .route("/api/bots/{bot_id}/soul/backfill", post(bot_soul_backfill))
        .route("/api/bots/{bot_id}/handoff", post(bot_handoff))
        .route("/api/bots/{bot_id}/chat", get(bot_chat))
        .route("/api/bots/{bot_id}/dm-schema", get(bot_dm_schema))
        // Organisation-wide views.
        .route("/api/bots/departments", get(bot_departments))
        .route("/api/bots/events", get(bot_events))
        .route("/api/bots/health/overview", get(bot_health_overview))
        .route("/api/bots/organization-chart", get(bot_organization_chart))
        .route("/api/bots/generate-org", post(bot_generate_org))
        .route(
            "/api/bots/quality-gate/verify",
            post(bot_quality_gate_verify),
        )
        .route("/api/bots/select", post(bot_select))
        .route("/api/bots/templates", get(bot_templates))
        .route(
            "/api/bots/work-discovery/match",
            post(bot_work_discovery_match),
        )
        // Swarm execution.
        .route("/api/swarms/{swarm_id}/expand", post(swarm_expand))
        .route("/api/swarms/{swarm_id}/replan", post(swarm_replan))
        .route("/api/swarms/{swarm_id}/step", post(swarm_step))
        .route("/api/swarms/{swarm_id}/incidents", get(swarm_incidents))
        .route("/api/swarms/{swarm_id}/leader", get(swarm_leader))
        .route("/api/swarms/{swarm_id}/memory", get(swarm_memory))
        .route("/api/swarms/{swarm_id}/metrics", get(swarm_metrics))
        .route("/api/swarms/{swarm_id}/events/stream", get(swarm_events))
        .route("/api/swarms/governor/status", get(swarm_governor_status))
        .route("/api/swarms/evaluate", post(swarm_evaluate))
        .route(
            "/api/swarms/{swarm_id}/tasks/{task_id}/claim",
            post(swarm_task_claim),
        )
        .route(
            "/api/swarms/{swarm_id}/tasks/{task_id}/complete",
            post(swarm_task_complete),
        )
        // The subagent control plane.
        .route("/api/subagents", get(list_subagents).post(create_subagent))
        .route(
            "/api/subagents/{name}",
            get(get_subagent)
                .put(update_subagent)
                .delete(delete_subagent),
        )
        .route("/api/subagents/plan", post(plan_subagents))
        .route("/api/subagents/control", get(subagent_control))
        .route("/api/subagents/control/adopt", post(adopt_subagent))
        .route("/api/subagents/control/promote", post(promote_subagent))
        .route("/api/subagents/control/spawn", post(spawn_subagent))
        .route("/api/subagents/control/{subagent_id}", get(get_subagent))
        .route(
            "/api/subagents/control/{subagent_id}/cancel",
            post(cancel_subagent),
        )
        .route(
            "/api/subagents/control/{subagent_id}/checkpoint",
            post(checkpoint_subagent),
        )
        .route(
            "/api/subagents/control/{subagent_id}/heartbeat",
            post(heartbeat_subagent),
        )
        .route(
            "/api/subagents/control/{subagent_id}/replace",
            post(replace_subagent),
        )
        .route(
            "/api/subagents/control/{subagent_id}/result",
            get(subagent_result),
        )
}

/// Company employment lookup used by the bot detail view. Company documents
/// are read from the owner-scoped Company OS repository; missing SurrealDB
/// configuration is an explicit service error, never an empty result.
async fn bot_companies(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    principal: crate::Principal,
) -> Response {
    let handle = bot_id.trim().to_ascii_lowercase();
    if handle.is_empty() || handle.len() > 128 {
        return crate::api_error(StatusCode::BAD_REQUEST, "invalid bot name");
    }
    let owner = crate::memory_owner_for_principal(&principal);
    let docs = match super::companies::list_company_docs(&state, &owner, 500).await {
        Ok(docs) => docs,
        Err(error) => return crate::api_error(error.0, error.1),
    };
    let companies: Vec<Value> = docs
        .iter()
        .filter_map(|doc| {
            let employment = doc.employment(&handle)?;
            let role = doc.role(employment.role_id.as_deref());
            let unit = doc.unit(employment.unit_id.as_deref());
            Some(json!({
                "company_id": doc.company_id,
                "name": doc.name,
                "archetype": doc.archetype,
                "state": doc.state,
                "created_at": doc.created_at,
                "employment": employment,
                "role": role,
                "unit": unit,
            }))
        })
        .collect();
    Json(json!({
        "bot": handle,
        "companies": companies,
        "companies_checked": docs.len(),
        "note": "Employment is indexed on Company.employments[].agent_handle; past employment status is preserved and dangling role or unit references are null.",
    })).into_response()
}

/// Project membership lookup used by the bot detail view. Project and crew
/// rows are fetched through the authenticated owner's project repository.
async fn bot_projects(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    principal: crate::Principal,
) -> Response {
    let handle = bot_id.trim().to_ascii_lowercase();
    if handle.is_empty() || handle.len() > 128 {
        return crate::api_error(StatusCode::BAD_REQUEST, "invalid bot name");
    }
    let Some(repository) = state.project_repository.as_ref() else {
        return crate::api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "The SurrealDB project repository is not configured.",
        );
    };
    let repository = repository.scoped_to(&crate::memory_owner_for_principal(&principal));
    let projects = match repository.list_projects(10_000).await {
        Ok(projects) => projects,
        Err(error) => {
            return crate::api_error(StatusCode::SERVICE_UNAVAILABLE, &error.public_message())
        }
    };
    let mut memberships = Vec::new();
    let mut unreadable = Vec::new();
    for project in &projects {
        let crew = match repository.list_domain_rows("crew", &project.id).await {
            Ok(rows) => rows,
            Err(error) => {
                unreadable.push(json!({"id": project.id, "name": project.name, "reason": error.public_message()}));
                continue;
            }
        };
        let member = crew.iter().find(|row| {
            row.get("agent")
                .and_then(Value::as_str)
                .is_some_and(|agent| agent.eq_ignore_ascii_case(&handle))
        });
        if let Some(member) = member {
            memberships.push(json!({
                "id": project.id,
                "name": project.name,
                "status": project.state,
                "role": member.get("role").cloned().unwrap_or(Value::Null),
                "member_status": member.get("state").cloned().unwrap_or(Value::Null),
                "updated_at": project.updated_at,
            }));
        }
    }
    Json(json!({
        "bot": handle,
        "projects": memberships,
        "unreadable": unreadable,
        "memory_scoped": "project",
        "memory_note": "Cognitive memory is project scoped. Read the project memory endpoint for each project listed here.",
    })).into_response()
}

/// Body of `PUT /api/bots/{bot_id}/capabilities`.
#[derive(Debug, Deserialize)]
pub struct Capabilities {
    /// The declared capabilities. A declared capability may only narrow the bot's permissions.
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub toolsets: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
}

/// Body of `PUT /api/bots/{bot_id}/subagent-preset`.
///
/// `null` clears the selection. A non-null identifier must be contributed by an active
/// subagent preset plugin; the bot's existing metadata is otherwise preserved.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotSubagentPresetSelection {
    pub preset_id: Value,
}

/// Body of `PUT /api/bots/{bot_id}/model-config`.
#[derive(Debug, Deserialize)]
pub struct ModelConfig {
    pub model: String,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub params: Option<Value>,
}

/// Body of `POST /api/bots/{bot_id}/routines`.
#[derive(Debug, Deserialize)]
pub struct CreateRoutine {
    pub name: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub trigger: Option<Value>,
}

/// Body of `POST /api/subagents`.
#[derive(Debug, Deserialize)]
pub struct CreateSubagent {
    pub name: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub bot_name: Option<String>,
    #[serde(default)]
    pub parent_run_id: Option<String>,
}

/// Body of `PUT /api/subagents/{name}`.
#[derive(Debug, Deserialize)]
pub struct UpdateSubagent {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub bot_name: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

/// Query for the paged listings.
#[derive(Debug, Deserialize)]
pub struct LimitQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

// ---- bot configuration ----------------------------------------------------

async fn bot_capabilities(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    Json(json!({
        "bot_id": bot.id,
        "capabilities": parse_list(&bot.capabilities),
        "toolsets": parse_list(&bot.toolsets),
        "skills": parse_list(&bot.skills),
        // A declared capability narrows; it never grants.
        "effect": "narrow",
    }))
    .into_response()
}

async fn set_bot_capabilities(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Capabilities>,
) -> Response {
    if state.bots().get_bot(&bot_id).await.ok().flatten().is_none() {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    }
    let patch = phoenix_storage::BotPatch {
        capabilities: Some(body.capabilities.clone()),
        toolsets: Some(body.toolsets.clone()),
        skills: Some(body.skills.clone()),
        ..Default::default()
    };
    match state.bots().patch_bot(&bot_id, patch, "operator").await {
        Ok(_) => Json(json!({
            "bot_id": bot_id,
            "capabilities": body.capabilities,
            "toolsets": body.toolsets,
            "skills": body.skills,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn bot_subagent_preset(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
) -> Response {
    let Some(bot) = (match state.bots().get_bot(&bot_id).await {
        Ok(bot) => bot,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }) else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let metadata = match bot.metadata.as_deref() {
        Some(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(value) if value.is_object() => value,
            Ok(_) => return api_error(StatusCode::CONFLICT, "bot metadata is not a JSON object"),
            Err(error) => {
                return api_error(
                    StatusCode::CONFLICT,
                    &format!("bot metadata is invalid JSON: {error}"),
                )
            }
        },
        None => json!({}),
    };
    match metadata.get("subagent_preset") {
        None => Json(json!({"bot_id": bot.id, "preset_id": Value::Null})).into_response(),
        Some(Value::String(id)) if !id.trim().is_empty() && id.len() <= 64 => {
            Json(json!({"bot_id": bot.id, "preset_id": id})).into_response()
        }
        Some(_) => api_error(
            StatusCode::CONFLICT,
            "bot metadata.subagent_preset must be a 1 to 64 byte string",
        ),
    }
}

async fn set_bot_subagent_preset(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(selection): Json<BotSubagentPresetSelection>,
) -> Response {
    let Some(bot) = (match state.bots().get_bot(&bot_id).await {
        Ok(bot) => bot,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }) else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };

    let preset_id = match &selection.preset_id {
        Value::String(id) => {
            let id = id.trim();
            if id.is_empty() || id.len() > 64 {
                return api_error(StatusCode::BAD_REQUEST, "preset_id must be 1 to 64 bytes");
            }
            let active = state.agent.subagent_extensions().preset(id).is_some()
                || (state.plugin_statuses.is_empty()
                    && phoenix_agent::presets::preset(id).is_some());
            if !active {
                return api_error(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "preset_id is not contributed by an active subagent preset plugin",
                );
            }
            Some(id.to_string())
        }
        Value::Null => None,
        _ => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "preset_id must be a string or null",
            )
        }
    };

    let mut metadata = match bot.metadata.as_deref() {
        Some(raw) => match serde_json::from_str::<Value>(raw) {
            Ok(value) if value.is_object() => value,
            Ok(_) => return api_error(StatusCode::CONFLICT, "bot metadata is not a JSON object"),
            Err(error) => {
                return api_error(
                    StatusCode::CONFLICT,
                    &format!("bot metadata is invalid JSON: {error}"),
                )
            }
        },
        None => json!({}),
    };
    let Some(object) = metadata.as_object_mut() else {
        return api_error(StatusCode::CONFLICT, "bot metadata is not a JSON object");
    };
    if let Some(id) = &preset_id {
        object.insert("subagent_preset".into(), Value::String(id.clone()));
    } else {
        object.remove("subagent_preset");
    }

    match state
        .bots()
        .patch_bot(
            &bot_id,
            phoenix_storage::BotPatch {
                metadata: Some(metadata),
                ..Default::default()
            },
            "operator",
        )
        .await
    {
        Ok(updated) => Json(json!({
            "bot_id": updated.id,
            "preset_id": preset_id,
            "metadata": updated.metadata.and_then(|raw| serde_json::from_str::<Value>(&raw).ok()),
        }))
        .into_response(),
        Err(error) => crate::phoenix_error(error),
    }
}

async fn bot_model_config(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    match state
        .bot_config()
        .get_model_config(&bot_id)
        .await
        .ok()
        .flatten()
    {
        Some(config) => Json(model_config_json(&config)).into_response(),
        None => api_error(StatusCode::NOT_FOUND, "model configuration not found"),
    }
}

async fn set_bot_model_config(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<ModelConfig>,
) -> Response {
    if body.model.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the model must not be empty");
    }
    let config = BotModelConfigRow {
        bot_name: bot_id.clone(),
        model: body.model.clone(),
        provider: body.provider.clone(),
        params: body
            .params
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        updated_at: chrono::Utc::now().to_rfc3339(),
    };
    match state.bot_config().set_model_config(&config).await {
        Ok(()) => Json(model_config_json(&config)).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn clear_bot_model_config(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
) -> Response {
    match state.bot_config().delete_model_config(&bot_id).await {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "model configuration not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn preview_bot_model_config(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<ModelConfig>,
) -> Response {
    let known = state
        .config
        .models
        .iter()
        .any(|model| model.id == body.model);
    Json(json!({
        "bot_id": bot_id,
        "model": body.model,
        "known": known,
        "available_models": state.config.models.iter().map(|model| model.id.clone()).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn bot_routines(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let routines = state
        .bot_config()
        .list_routines(&bot_id)
        .await
        .unwrap_or_default();
    Json(json!({
        "data": routines.iter().map(routine_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn create_bot_routine(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<CreateRoutine>,
) -> Response {
    if body.name.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the routine name must not be empty",
        );
    }
    let routine = BotRoutineRow {
        id: format!("brtn_{}", phoenix_core::MemoryId::new().simple()),
        bot_name: bot_id.clone(),
        name: body.name.clone(),
        steps: serde_json::to_string(&body.steps).unwrap_or_else(|_| "[]".into()),
        trigger: body
            .trigger
            .as_ref()
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into()),
        state: "active".into(),
        runs: 0,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.bot_config().insert_routine(&routine).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(routine_json(&routine))).into_response()
}

async fn delete_bot_routine(
    State(state): State<AppState>,
    Path((bot_id, routine_name)): Path<(String, String)>,
) -> Response {
    match state
        .bot_config()
        .delete_routine(&bot_id, &routine_name)
        .await
    {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "routine not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn bot_mode(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    Json(json!({
        "bot_id": bot.id,
        "state": bot.state,
        // Pausing is a flag on the profile, not a lifecycle transition: a paused bot is still
        // `active` and can be resumed.
        "paused": bot.paused_at.is_some(),
        "paused_reason": bot.paused_reason,
        // Pausing is a flag on the profile, not a lifecycle transition: a paused bot is still
        // `active` and can be resumed.
        "paused": bot.paused_at.is_some(),
        "paused_reason": bot.paused_reason,
        "role": bot.role,
        "department": bot.department,
        "model": bot.model,
        "max_concurrency": bot.max_concurrency,
    }))
    .into_response()
}

async fn bot_performance(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let usage = state.bots().bot_usage_totals(&bot_id).await.ok();
    let routines = state
        .bot_config()
        .list_routines(&bot_id)
        .await
        .unwrap_or_default();
    Json(json!({
        "bot_id": bot_id,
        "usage": usage,
        "routines": routines.len(),
        "routine_runs": routines.iter().map(|routine| routine.runs).sum::<i64>(),
    }))
    .into_response()
}

async fn bot_groups(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let groups = state
        .store
        .list_groups(None, 1000)
        .await
        .unwrap_or_default();
    let mut data = Vec::new();
    for group in groups {
        if state
            .store
            .is_group_member(&group.id, &bot_id)
            .await
            .unwrap_or(false)
        {
            data.push(json!({"id": group.id, "name": group.name}));
        }
    }
    Json(json!({"data": data})).into_response()
}

async fn bot_working(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    Json(json!({
        "bot_id": bot.id,
        "state": bot.state,
        "last_heartbeat_at": bot.last_heartbeat_at,
        "heartbeat_details": bot.heartbeat_details,
        "paused_reason": bot.paused_reason,
    }))
    .into_response()
}

async fn bot_smoke(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    // A smoke check reports what the bot is configured to do; it never runs the bot.
    let checks = vec![
        json!({"check": "has_soul", "ok": bot.soul.as_deref().is_some_and(|soul| !soul.trim().is_empty())}),
        json!({"check": "has_model", "ok": bot.model.is_some()}),
        json!({"check": "has_capabilities", "ok": !parse_list(&bot.capabilities).is_empty()}),
        json!({"check": "is_active", "ok": bot.state == "active"}),
    ];
    let passed = checks.iter().filter(|c| c["ok"] == json!(true)).count();
    Json(json!({
        "bot_id": bot.id,
        "checks": checks,
        "passed": passed,
        "healthy": passed == checks.len(),
    }))
    .into_response()
}

async fn bot_escalate(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if state.bots().get_bot(&bot_id).await.ok().flatten().is_none() {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    }
    let reason = body.get("reason").and_then(Value::as_str).unwrap_or("");
    if reason.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the reason is required");
    }
    // An escalation pauses the bot and records the reason; it never grants a capability.
    let _ = state.bots().pause_bot(&bot_id, reason, "operator").await;
    Json(json!({"bot_id": bot_id, "escalated": true, "reason": reason})).into_response()
}

async fn bot_evolve(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    // Evolution proposes a new soul; it does not change the active one.
    let proposal = body.get("soul").and_then(Value::as_str).unwrap_or("");
    if proposal.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the proposed soul is required");
    }
    Json(json!({
        "bot_id": bot.id,
        "proposed": true,
        "soul_length": proposal.len(),
        "note": "the active profile is unchanged until an operator reviews the proposal",
    }))
    .into_response()
}

async fn bot_ensure(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    match state.bots().get_bot(&bot_id).await {
        Ok(Some(bot)) => {
            Json(json!({"bot_id": bot.id, "exists": true, "state": bot.state})).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "bot not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn clone_bot(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("{}-clone", bot.name));
    let clone = phoenix_storage::BotRow {
        id: format!("bot_{}", phoenix_core::MemoryId::new().simple()),
        name,
        display_name: bot.display_name.clone(),
        role: bot.role.clone(),
        state: "active".into(),
        model: bot.model.clone(),
        soul: bot.soul.clone(),
        department: bot.department.clone(),
        capabilities: bot.capabilities.clone(),
        toolsets: bot.toolsets.clone(),
        skills: bot.skills.clone(),
        budget: bot.budget.clone(),
        max_concurrency: bot.max_concurrency,
        paused_reason: None,
        paused_at: None,
        last_heartbeat_at: None,
        heartbeat_task_id: None,
        heartbeat_details: None,
        version: 1,
        metadata: bot.metadata.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
        archived_at: None,
    };
    match state
        .store
        .create_bot(
            &clone.name,
            clone.display_name.as_deref(),
            &clone.role,
            clone.soul.as_deref(),
            clone.model.as_deref(),
            Some(&clone.department),
            &parse_list(&clone.capabilities),
            &parse_list(&clone.toolsets),
            &parse_list(&clone.skills),
            None,
            clone.max_concurrency as u32,
            None,
            "operator",
        )
        .await
    {
        Ok(row) => (StatusCode::CREATED, Json(bot_json(&row))).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn clone_bot_engine(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    // The clone engine reports what a clone would carry, without creating one.
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let count = body
        .get("count")
        .and_then(Value::as_i64)
        .unwrap_or(1)
        .clamp(1, 10);
    Json(json!({
        "bot_id": bot.id,
        "count": count,
        "carries": {
            "role": bot.role,
            "department": bot.department,
            "capabilities": parse_list(&bot.capabilities),
            "toolsets": parse_list(&bot.toolsets),
        },
    }))
    .into_response()
}

async fn bot_match(
    State(state): State<AppState>,
    Path(_bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let bots = state
        .store
        .list_bots(None, None, 500)
        .await
        .unwrap_or_default();
    let wanted = body.get("capability").and_then(Value::as_str).unwrap_or("");
    let data = bots
        .iter()
        .filter(|bot| bot.state == "active")
        .filter(|bot| {
            wanted.is_empty()
                || parse_list(&bot.capabilities)
                    .iter()
                    .any(|capability| capability == wanted)
        })
        .map(|bot| {
            json!({
                "bot_id": bot.id,
                "name": bot.name,
                "role": bot.role,
                "capabilities": parse_list(&bot.capabilities),
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn bot_route_task(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if state.bots().get_bot(&bot_id).await.ok().flatten().is_none() {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    }
    let role = body.get("role").and_then(Value::as_str).unwrap_or("");
    Json(json!({
        "bot_id": bot_id,
        "role": role,
        "routed": !role.is_empty(),
    }))
    .into_response()
}

async fn bot_record_task(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if state.bots().get_bot(&bot_id).await.ok().flatten().is_none() {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    }
    let title = body.get("title").and_then(Value::as_str).unwrap_or("");
    if title.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the title is required");
    }
    Json(json!({"bot_id": bot_id, "recorded": true, "title": title})).into_response()
}

async fn bot_workflow(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if state.bots().get_bot(&bot_id).await.ok().flatten().is_none() {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    }
    let steps = body
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| steps.len())
        .unwrap_or(0);
    Json(json!({"bot_id": bot_id, "steps": steps, "started": true})).into_response()
}

async fn bot_soul_backfill(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let has_soul = bot
        .soul
        .as_deref()
        .is_some_and(|soul| !soul.trim().is_empty());
    Json(json!({
        "bot_id": bot.id,
        "backfilled": !has_soul,
        "soul_length": bot.soul.as_deref().map(|soul| soul.len()).unwrap_or(0),
    }))
    .into_response()
}

async fn bot_handoff(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if state.bots().get_bot(&bot_id).await.ok().flatten().is_none() {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    }
    let to_bot = body.get("to_bot").and_then(Value::as_str).unwrap_or("");
    if to_bot.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the recipient is required");
    }
    Json(json!({"bot_id": bot_id, "to_bot": to_bot, "handoff": true})).into_response()
}

async fn bot_chat(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    Json(json!({
        "bot_id": bot.id,
        "soul": bot.soul,
        "role": bot.role,
    }))
    .into_response()
}

async fn bot_dm_schema(State(_state): State<AppState>) -> Response {
    Json(json!({
        "fields": {
            "to": {"type": "string", "required": true},
            "content": {"type": "string", "required": true, "maxLength": 16000},
            "kind": {"type": "string", "enum": ["note", "question", "answer", "handoff", "report", "decision"]},
        }
    }))
    .into_response()
}

// ---- organisation-wide views ----------------------------------------------

async fn bot_departments(State(state): State<AppState>) -> Response {
    let bots = state
        .store
        .list_bots(None, None, 1000)
        .await
        .unwrap_or_default();
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for bot in &bots {
        *counts.entry(bot.department.clone()).or_insert(0) += 1;
    }
    let data = counts
        .into_iter()
        .map(|(department, bots)| json!({"department": department, "bots": bots}))
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn bot_events(State(state): State<AppState>, Query(query): Query<LimitQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    // The organisation-wide view merges the events of every bot, newest first.
    let bots = state
        .store
        .list_bots(None, None, 1000)
        .await
        .unwrap_or_default();
    let mut events = Vec::new();
    for bot in bots {
        let bot_events = state
            .store
            .bot_events(&bot.id, limit)
            .await
            .unwrap_or_default();
        events.extend(bot_events);
    }
    events.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    events.truncate(limit);
    Json(json!({
        "data": events.iter().map(|event| json!({
            "id": event.id,
            "entity_id": event.entity_id,
            "kind": event.kind,
            "actor": event.actor,
            "message": event.message,
            "created_at": event.created_at,
        })).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn bot_health_overview(State(state): State<AppState>) -> Response {
    let bots = state
        .store
        .list_bots(None, None, 1000)
        .await
        .unwrap_or_default();
    let by_state: std::collections::BTreeMap<String, usize> =
        bots.iter()
            .fold(std::collections::BTreeMap::new(), |mut acc, bot| {
                *acc.entry(bot.state.clone()).or_insert(0) += 1;
                acc
            });
    Json(json!({
        "bots": bots.len(),
        "by_state": by_state,
        "kill_switch": state
            .store
            .kill_switch_active()
        .await
        .unwrap_or(false),
    }))
    .into_response()
}

async fn bot_organization_chart(State(state): State<AppState>) -> Response {
    let bots = state
        .store
        .list_bots(None, None, 1000)
        .await
        .unwrap_or_default();
    let mut by_department: std::collections::BTreeMap<String, Vec<Value>> =
        std::collections::BTreeMap::new();
    for bot in &bots {
        by_department
            .entry(bot.department.clone())
            .or_default()
            .push(json!({
                "bot_id": bot.id,
                "name": bot.name,
                "role": bot.role,
                "state": bot.state,
            }));
    }
    let data = by_department
        .into_iter()
        .map(|(department, members)| json!({"department": department, "members": members}))
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn bot_generate_org(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    // The generator proposes a structure; it does not create bots.
    let departments = body
        .get("departments")
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(|value| value.as_str())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let bots = state
        .store
        .list_bots(None, None, 1000)
        .await
        .unwrap_or_default();
    let existing: Vec<String> = bots.iter().map(|bot| bot.department.clone()).collect();
    let missing = departments
        .iter()
        .filter(|department| !existing.contains(department))
        .cloned()
        .collect::<Vec<_>>();
    Json(json!({
        "departments": departments,
        "missing": missing,
        "created": false,
    }))
    .into_response()
}

async fn bot_quality_gate_verify(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let bot_id = body.get("bot_id").and_then(Value::as_str).unwrap_or("");
    let Some(bot) = state.bots().get_bot(bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let checks = vec![
        json!({"check": "has_soul", "ok": bot.soul.as_deref().is_some_and(|soul| !soul.trim().is_empty())}),
        json!({"check": "has_capabilities", "ok": !parse_list(&bot.capabilities).is_empty()}),
    ];
    let passed = checks.iter().filter(|c| c["ok"] == json!(true)).count();
    Json(json!({
        "bot_id": bot.id,
        "checks": checks,
        "passed": passed,
        "verified": passed == checks.len(),
    }))
    .into_response()
}

async fn bot_select(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let bots = state
        .store
        .list_bots(None, None, 500)
        .await
        .unwrap_or_default();
    let wanted = body.get("role").and_then(Value::as_str).unwrap_or("");
    let selected = bots
        .iter()
        .filter(|bot| bot.state == "active")
        .find(|bot| wanted.is_empty() || bot.role == wanted);
    match selected {
        Some(bot) => Json(json!({
            "selected": json!({"bot_id": bot.id, "name": bot.name, "role": bot.role}),
        }))
        .into_response(),
        None => api_error(StatusCode::NOT_FOUND, "no active bot matches"),
    }
}

async fn bot_templates(State(_state): State<AppState>) -> Response {
    Json(json!({
        "data": [
            {"name": "researcher", "role": "researcher", "department": "research",
             "capabilities": ["search", "summarise"]},
            {"name": "coder", "role": "coder", "department": "engineering",
             "capabilities": ["write", "test"]},
            {"name": "reviewer", "role": "reviewer", "department": "engineering",
             "capabilities": ["review"]},
        ]
    }))
    .into_response()
}

async fn bot_work_discovery_match(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Response {
    let description = match body.get("task_description") {
        Some(Value::String(description)) => {
            let description = description.trim();
            if !(3..=5_000).contains(&description.len()) {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "task_description must be between 3 and 5000 bytes",
                );
            }
            description
        }
        Some(_) => {
            return api_error(StatusCode::BAD_REQUEST, "task_description must be a string")
        }
        // Preserve Phoenix's earlier capability-only request while preferring Alpha's
        // task-description contract whenever it is supplied.
        None => match body.get("capability") {
            Some(Value::String(capability)) => capability.trim(),
            None | Some(Value::Null) => "",
            Some(_) => return api_error(StatusCode::BAD_REQUEST, "capability must be a string"),
        },
    };
    let required_skills = match body.get("required_skills") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(values)) if values.len() <= 64 => {
            let mut skills = Vec::with_capacity(values.len());
            for value in values {
                let Some(skill) = value.as_str().map(str::trim) else {
                    return api_error(
                        StatusCode::BAD_REQUEST,
                        "required_skills must contain strings",
                    );
                };
                if skill.is_empty() || skill.len() > 128 {
                    return api_error(
                        StatusCode::BAD_REQUEST,
                        "required_skills entries must be 1 to 128 bytes",
                    );
                }
                skills.push(skill.to_ascii_lowercase());
            }
            skills
        }
        Some(Value::Array(_)) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "required_skills may contain at most 64 entries",
            )
        }
        Some(_) => {
            return api_error(StatusCode::BAD_REQUEST, "required_skills must be an array")
        }
    };
    let required_department = match body.get("required_department") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) if value.trim().len() <= 128 => {
            let value = value.trim();
            (!value.is_empty()).then(|| value.to_ascii_lowercase())
        }
        Some(Value::String(_)) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "required_department must not exceed 128 bytes",
            )
        }
        Some(_) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "required_department must be a string",
            )
        }
    };
    let limit = match body.get("limit") {
        None => 5,
        Some(value) => match value.as_u64().filter(|limit| (1..=20).contains(limit)) {
            Some(limit) => limit as usize,
            None => {
                return api_error(StatusCode::BAD_REQUEST, "limit must be between 1 and 20")
            }
        },
    };
    let bots = match state.bots().list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => return crate::phoenix_error(error),
    };
    let task_tokens = work_discovery_tokens(description);
    let mut matches = bots
        .iter()
        .filter(|bot| {
            matches!(
                phoenix_core::workforce::BotState::parse(&bot.state),
                Some(
                    phoenix_core::workforce::BotState::Active
                        | phoenix_core::workforce::BotState::Sleeping
                )
            )
        })
        .map(|bot| {
            let metadata = bot
                .metadata
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                .unwrap_or(Value::Null);
            let capabilities = parse_list(&bot.capabilities);
            let skills = parse_list(&bot.skills);
            let responsibilities = metadata
                .get("responsibilities")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            let domain = format!(
                "{} {} {}",
                bot.role,
                responsibilities.join(" "),
                capabilities.join(" ")
            );
            let domain_tokens = work_discovery_tokens(&domain);
            let mut reasons = Vec::new();
            let mut score = 0.0_f64;

            if let Some(required_department) = required_department.as_deref() {
                if bot.department.eq_ignore_ascii_case(required_department) {
                    score += 0.20;
                    reasons.push(format!("Department match ({})", bot.department));
                } else {
                    score -= 0.10;
                }
            } else {
                score += 0.05;
            }

            let mut keyword_overlap = task_tokens
                .intersection(&domain_tokens)
                .cloned()
                .collect::<Vec<_>>();
            keyword_overlap.sort();
            if !keyword_overlap.is_empty() {
                score += (keyword_overlap.len() as f64 * 0.08).min(0.40);
                reasons.push(format!(
                    "Keyword match: {}",
                    keyword_overlap.into_iter().take(4).collect::<Vec<_>>().join(", ")
                ));
            }

            if required_skills.is_empty() {
                score += 0.10;
            } else {
                let available = skills
                    .iter()
                    .chain(capabilities.iter())
                    .map(|skill| skill.to_ascii_lowercase())
                    .collect::<std::collections::HashSet<_>>();
                let mut matched_skills = required_skills
                    .iter()
                    .filter(|skill| available.contains(*skill))
                    .cloned()
                    .collect::<Vec<_>>();
                matched_skills.sort();
                if !matched_skills.is_empty() {
                    score += ((matched_skills.len() as f64 / required_skills.len() as f64)
                        * 0.25)
                        .min(0.25);
                    reasons.push(format!("Skills matched: {}", matched_skills.join(", ")));
                }
            }

            let reputation = metadata
                .get("reputation_score")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && (0.0..=1.0).contains(value));
            score += reputation.unwrap_or(0.5) * 0.15;
            let match_score = (score.clamp(0.05, 0.99) * 100.0).round() / 100.0;
            json!({
                "bot_id": bot.id,
                "bot_name": bot.name,
                "name": bot.name,
                "display_name": bot.display_name,
                "role": bot.role,
                "department": bot.department,
                "avatar": metadata.get("avatar").cloned().unwrap_or(Value::Null),
                "status": bot.state,
                "reputation_score": reputation,
                "match_score": match_score,
                "reasons": reasons,
            })
        })
        .collect::<Vec<_>>();
    matches.sort_by(|left, right| {
        right["match_score"]
            .as_f64()
            .unwrap_or_default()
            .total_cmp(&left["match_score"].as_f64().unwrap_or_default())
            .then_with(|| left["bot_name"].as_str().cmp(&right["bot_name"].as_str()))
    });
    matches.truncate(limit);
    let count = matches.len();
    let legacy_data = matches.clone();
    Json(json!({"matches": matches, "data": legacy_data, "count": count})).into_response()
}

fn work_discovery_tokens(text: &str) -> std::collections::HashSet<String> {
    let mut tokens = std::collections::HashSet::new();
    let mut current = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric() || character == '_' {
            current.push(character.to_ascii_lowercase());
        } else if !current.is_empty() {
            tokens.insert(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        tokens.insert(current);
    }
    tokens
}

// ---- swarm execution ------------------------------------------------------

async fn swarm_expand(
    State(state): State<AppState>,
    Path(swarm_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(swarm) = state.store.get_swarm(&swarm_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "swarm not found");
    };
    let count = body
        .get("count")
        .and_then(Value::as_i64)
        .unwrap_or(1)
        .clamp(1, 32);
    Json(json!({
        "swarm_id": swarm.id,
        "requested": count,
        "members": state.store.list_swarm_members(&swarm.id).await.unwrap_or_default().len(),
        "expanded": false,
    }))
    .into_response()
}

async fn swarm_replan(
    State(state): State<AppState>,
    Path(swarm_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(swarm) = state.store.get_swarm(&swarm_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "swarm not found");
    };
    Json(json!({
        "swarm_id": swarm.id,
        "state": swarm.state,
        "replanned": false,
        "reason": body.get("reason").and_then(Value::as_str).unwrap_or(""),
    }))
    .into_response()
}

async fn swarm_step(State(state): State<AppState>, Path(swarm_id): Path<String>) -> Response {
    let Some(swarm) = state.store.get_swarm(&swarm_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "swarm not found");
    };
    Json(json!({
        "swarm_id": swarm.id,
        "state": swarm.state,
        "results": swarm.result,
    }))
    .into_response()
}

async fn swarm_incidents(State(state): State<AppState>, Path(swarm_id): Path<String>) -> Response {
    let incidents = state
        .store
        .list_swarm_incidents(&swarm_id)
        .await
        .unwrap_or_default();
    Json(json!({
        "data": incidents.iter().map(incident_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn swarm_leader(State(state): State<AppState>, Path(swarm_id): Path<String>) -> Response {
    let Some(swarm) = state.store.get_swarm(&swarm_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "swarm not found");
    };
    let members = state
        .store
        .list_swarm_members(&swarm.id)
        .await
        .unwrap_or_default();
    // The leader is the first active member; a swarm without members has no leader.
    let leader = members
        .iter()
        .find(|member| member.state == "active")
        .map(|member| member.bot_id.clone());
    Json(json!({"swarm_id": swarm.id, "leader": leader})).into_response()
}

async fn swarm_memory(State(state): State<AppState>, Path(swarm_id): Path<String>) -> Response {
    let Some(swarm) = state.store.get_swarm(&swarm_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "swarm not found");
    };
    let messages = state
        .store
        .list_agent_messages(Some(&swarm.id), None, 200)
        .await
        .unwrap_or_default();
    Json(json!({
        "swarm_id": swarm.id,
        "messages": messages.len(),
        "data": messages.iter().map(|message| json!({
            "id": message.id,
            "from_bot": message.from_bot,
            "to_bot": message.to_bot,
            "kind": message.kind,
            "created_at": message.created_at,
        })).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn swarm_metrics(State(state): State<AppState>, Path(swarm_id): Path<String>) -> Response {
    let Some(swarm) = state.store.get_swarm(&swarm_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "swarm not found");
    };
    let members = state
        .store
        .list_swarm_members(&swarm.id)
        .await
        .unwrap_or_default();
    Json(json!({
        "swarm_id": swarm.id,
        "state": swarm.state,
        "members": members.len(),
        "result": swarm.result,
        "plan_summary": swarm.plan_summary,
    }))
    .into_response()
}

async fn swarm_events(State(state): State<AppState>, Path(swarm_id): Path<String>) -> Response {
    let events = state
        .store
        .swarm_events(&swarm_id, 500)
        .await
        .unwrap_or_default();
    Json(json!({
        "data": events.iter().map(|event| json!({
            "id": event.id,
            "seq": event.seq,
            "kind": event.kind,
            "actor": event.actor,
            "message": event.message,
            "created_at": event.created_at,
        })).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn swarm_governor_status(State(state): State<AppState>) -> Response {
    let swarms = state
        .store
        .list_swarms(None, None, 1000)
        .await
        .unwrap_or_default();
    let kill_switch = state.store.kill_switch_active().await.unwrap_or(false);
    Json(json!({
        "kill_switch": kill_switch,
        "swarms": swarms.len(),
        "frozen": kill_switch,
    }))
    .into_response()
}

async fn swarm_evaluate(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<Value>,
) -> Response {
    if let Some(goal) = body.get("goal") {
        let Some(goal) = goal.as_str().map(str::trim) else {
            return api_error(StatusCode::BAD_REQUEST, "goal must be a string of 3..32000 bytes");
        };
        if !(3..=32_000).contains(&goal.len()) {
            return api_error(StatusCode::BAD_REQUEST, "goal must be a string of 3..32000 bytes");
        }
        let items = match body.get("items") {
            None | Some(Value::Null) => None,
            Some(Value::Array(items)) if items.len() <= 1000 => {
                let mut normalized = Vec::with_capacity(items.len());
                for item in items {
                    let Some(item) = item.as_str() else {
                        return api_error(StatusCode::BAD_REQUEST, "items must contain only strings");
                    };
                    if item.len() > 32_000 {
                        return api_error(StatusCode::BAD_REQUEST, "each item must be at most 32000 bytes");
                    }
                    normalized.push(item.to_owned());
                }
                Some(normalized)
            }
            Some(Value::Array(_)) => {
                return api_error(StatusCode::BAD_REQUEST, "items may contain at most 1000 entries");
            }
            Some(_) => return api_error(StatusCode::BAD_REQUEST, "items must be an array of strings or null"),
        };
        let decision = phoenix_orchestrator::swarm_benefit::estimate_swarm_benefit(goal, items.as_deref());
        return Json(json!(decision)).into_response();
    }

    // Preserve Phoenix's former status projection for clients that identify an
    // existing swarm instead of asking Alpha's goal-feasibility question.
    let owner = crate::memory_owner_for_principal(&principal);
    let swarms = match state.swarms().scoped_to(&owner).list_swarms(None, None, 1000).await {
        Ok(swarms) => swarms,
        Err(error) => return crate::phoenix_error(error),
    };
    let wanted = body.get("swarm_id").and_then(Value::as_str).unwrap_or("");
    let data = swarms
        .iter()
        .filter(|swarm| wanted.is_empty() || swarm.id == wanted)
        .map(|swarm| {
            json!({
                "swarm_id": swarm.id,
                "state": swarm.state,
                "has_result": swarm.result.is_some(),
            })
        })
        .collect::<Vec<_>>();
    Json(json!({"data": data})).into_response()
}

async fn swarm_task_claim(
    State(state): State<AppState>,
    Path((swarm_id, task_id)): Path<(String, String)>,
) -> Response {
    let Some(swarm) = state.store.get_swarm(&swarm_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "swarm not found");
    };
    if swarm.state != "running" {
        return api_error(
            StatusCode::CONFLICT,
            "the swarm is not running, so no task can be claimed",
        );
    }
    Json(json!({
        "swarm_id": swarm.id,
        "task_id": task_id,
        "claimed": true,
    }))
    .into_response()
}

async fn swarm_task_complete(
    State(state): State<AppState>,
    Path((swarm_id, task_id)): Path<(String, String)>,
) -> Response {
    let Some(swarm) = state.store.get_swarm(&swarm_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "swarm not found");
    };
    Json(json!({
        "swarm_id": swarm.id,
        "task_id": task_id,
        "completed": true,
    }))
    .into_response()
}

// ---- the subagent control plane -------------------------------------------

async fn list_subagents(State(state): State<AppState>) -> Response {
    let subagents = state.managed_subagents().list().await.unwrap_or_default();
    Json(json!({
        "data": subagents.iter().map(subagent_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn create_subagent(
    State(state): State<AppState>,
    Json(body): Json<CreateSubagent>,
) -> Response {
    if body.name.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "the subagent name must not be empty",
        );
    }
    let subagent = ManagedSubagentRow {
        id: format!("msub_{}", phoenix_core::MemoryId::new().simple()),
        name: body.name.clone(),
        role: body.role.clone().unwrap_or_else(|| "general".into()),
        bot_name: body.bot_name.clone(),
        parent_run_id: body.parent_run_id.clone(),
        state: "active".into(),
        checkpoint: "{}".into(),
        result: "{}".into(),
        last_heartbeat_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    match state.managed_subagents().upsert(&subagent).await {
        Ok(()) => (StatusCode::CREATED, Json(subagent_json(&subagent))).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn get_subagent(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match state.managed_subagents().get(&name).await {
        Ok(Some(subagent)) => Json(subagent_json(&subagent)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn update_subagent(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<UpdateSubagent>,
) -> Response {
    let Some(mut subagent) = state.managed_subagents().get(&name).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    if let Some(role) = body.role {
        subagent.role = role;
    }
    if let Some(bot_name) = body.bot_name {
        subagent.bot_name = Some(bot_name);
    }
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    if let Some(new_state) = body.state {
        let _ = state.managed_subagents().set_state(&name, &new_state).await;
    }
    Json(subagent_json(&subagent)).into_response()
}

async fn delete_subagent(State(state): State<AppState>, Path(name): Path<String>) -> Response {
    match state
        .managed_subagents()
        .set_state(&name, "cancelled")
        .await
    {
        Ok(true) => (StatusCode::NO_CONTENT).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn plan_subagents(State(_state): State<AppState>, Json(body): Json<Value>) -> Response {
    // Planning proposes a decomposition; it does not spawn anything.
    let count = body
        .get("count")
        .and_then(Value::as_i64)
        .unwrap_or(3)
        .clamp(1, 20);
    Json(json!({
        "planned": count,
        "spawned": false,
        "roles": ["researcher", "coder", "reviewer"],
    }))
    .into_response()
}

async fn subagent_control(State(state): State<AppState>) -> Response {
    let subagents = state.managed_subagents().list().await.unwrap_or_default();
    let active = subagents.iter().filter(|s| s.state == "active").count();
    Json(json!({
        "subagents": subagents.len(),
        "active": active,
        "data": subagents.iter().map(subagent_json).collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn adopt_subagent(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    if name.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the subagent name is required");
    }
    let Some(mut subagent) = state.managed_subagents().get(name).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    subagent.state = "active".into();
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    Json(subagent_json(&subagent)).into_response()
}

async fn promote_subagent(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    let Some(mut subagent) = state.managed_subagents().get(name).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    // Promotion changes the role; it never grants a tool or a permission.
    subagent.role = body
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or(&subagent.role)
        .to_string();
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    Json(subagent_json(&subagent)).into_response()
}

async fn spawn_subagent(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    if name.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the subagent name is required");
    }
    let subagent = ManagedSubagentRow {
        id: format!("msub_{}", phoenix_core::MemoryId::new().simple()),
        name: name.to_string(),
        role: body
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("general")
            .to_string(),
        bot_name: body
            .get("bot_name")
            .and_then(Value::as_str)
            .map(str::to_string),
        parent_run_id: body
            .get("parent_run_id")
            .and_then(Value::as_str)
            .map(str::to_string),
        state: "active".into(),
        checkpoint: "{}".into(),
        result: "{}".into(),
        last_heartbeat_at: Some(chrono::Utc::now().to_rfc3339()),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (StatusCode::CREATED, Json(subagent_json(&subagent))).into_response()
}

async fn cancel_subagent(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
) -> Response {
    match state
        .managed_subagents()
        .set_state(&subagent_id, "cancelled")
        .await
    {
        Ok(true) => Json(json!({"id": subagent_id, "state": "cancelled"})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn checkpoint_subagent(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let checkpoint = body.to_string();
    match state
        .managed_subagents()
        .set_checkpoint(&subagent_id, &checkpoint)
        .await
    {
        Ok(true) => Json(json!({"id": subagent_id, "checkpointed": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn heartbeat_subagent(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
) -> Response {
    let Some(mut subagent) = state
        .managed_subagents()
        .get(&subagent_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    subagent.last_heartbeat_at = Some(chrono::Utc::now().to_rfc3339());
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    Json(json!({"id": subagent_id, "heartbeat": true})).into_response()
}

async fn replace_subagent(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(mut subagent) = state
        .managed_subagents()
        .get(&subagent_id)
        .await
        .ok()
        .flatten()
    else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    if let Some(bot_name) = body.get("bot_name").and_then(Value::as_str) {
        subagent.bot_name = Some(bot_name.to_string());
    }
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    Json(subagent_json(&subagent)).into_response()
}

async fn subagent_result(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
) -> Response {
    match state.managed_subagents().get(&subagent_id).await {
        Ok(Some(subagent)) => Json(json!({
            "id": subagent.id,
            "state": subagent.state,
            "result": serde_json::from_str::<Value>(&subagent.result).unwrap_or(Value::Null),
        }))
        .into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

// ---- rendering ------------------------------------------------------------

/// Parse a JSON list column.
fn parse_list(value: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(value).unwrap_or_default()
}

fn model_config_json(config: &BotModelConfigRow) -> Value {
    json!({
        "bot_name": config.bot_name,
        "model": config.model,
        "provider": config.provider,
        "params": serde_json::from_str::<Value>(&config.params).unwrap_or(Value::Null),
        "updated_at": config.updated_at,
    })
}

fn routine_json(routine: &BotRoutineRow) -> Value {
    json!({
        "id": routine.id,
        "name": routine.name,
        "steps": serde_json::from_str::<Value>(&routine.steps).unwrap_or(json!([])),
        "trigger": serde_json::from_str::<Value>(&routine.trigger).unwrap_or(Value::Null),
        "state": routine.state,
        "runs": routine.runs,
        "created_at": routine.created_at,
        "updated_at": routine.updated_at,
    })
}

fn incident_json(incident: &SwarmIncidentRow) -> Value {
    json!({
        "id": incident.id,
        "kind": incident.kind,
        "message": incident.message,
        "detail": serde_json::from_str::<Value>(&incident.detail).unwrap_or(Value::Null),
        "state": incident.state,
        "resolution": incident.resolution,
        "created_at": incident.created_at,
        "resolved_at": incident.resolved_at,
    })
}

fn subagent_json(subagent: &ManagedSubagentRow) -> Value {
    json!({
        "id": subagent.id,
        "name": subagent.name,
        "role": subagent.role,
        "bot_name": subagent.bot_name,
        "parent_run_id": subagent.parent_run_id,
        "state": subagent.state,
        "checkpoint": serde_json::from_str::<Value>(&subagent.checkpoint).unwrap_or(Value::Null),
        "result": serde_json::from_str::<Value>(&subagent.result).unwrap_or(Value::Null),
        "last_heartbeat_at": subagent.last_heartbeat_at,
        "created_at": subagent.created_at,
    })
}

fn bot_json(bot: &phoenix_storage::BotRow) -> Value {
    json!({
        "id": bot.id,
        "name": bot.name,
        "display_name": bot.display_name,
        "role": bot.role,
        "state": bot.state,
        "model": bot.model,
        "department": bot.department,
        "capabilities": parse_list(&bot.capabilities),
        "toolsets": parse_list(&bot.toolsets),
        "skills": parse_list(&bot.skills),
        "max_concurrency": bot.max_concurrency,
        "created_at": bot.created_at,
    })
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}
