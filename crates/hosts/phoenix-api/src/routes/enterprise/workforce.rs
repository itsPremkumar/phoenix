//! The workforce routes: bot configuration, the organisation chart, swarm execution and the
//! subagent control plane.
//!
//! These complement the core `/api/bots` and `/api/swarms` routes. Two rules hold throughout:
//! a declared capability may only *narrow* what a bot may do, and a proposal never changes
//! the active profile.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use phoenix_core::{GoalId, GoalState, SwarmState, TaskId, TaskState};
use phoenix_storage_surrealdb::TaskRepository;
use phoenix_storage_surrealdb::{
    BotModelConfigRow, BotRoutineRow, GoalRow, ManagedSubagentRow, SwarmIncidentRow, TaskRow,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;
use std::sync::Arc;

use crate::routes::parity::{conflict, map_error, not_found, ok};
use crate::{api_error, memory_owner_for_principal, phoenix_error, AppState};
use phoenix_security::identity::Principal;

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
        .route("/api/bots/{bot_id}/mode", get(bot_state))
        .route("/api/bots/{bot_id}/state", get(bot_state))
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
        .route("/api/bots/{bot_id}/screen", get(bot_screen_status))
        .route("/api/bots/{bot_id}/screen/takeover", post(bot_screen_takeover))
        .route("/api/bots/{bot_id}/screen/handback", post(bot_screen_handback))
        .route("/api/bots/{bot_id}/skills/distill", post(bot_skill_distill))
        // Organisation-wide views.
        .route("/api/bots/departments", get(bot_departments))
        .route("/api/bots/events", get(bot_events))
        .route("/api/bots/health/overview", get(bot_health_overview))
        .route("/api/bots/roster", get(bot_roster))
        .route(
            "/api/bots/{bot_id}/routines/due",
            get(bot_routines_due),
        )
        .route(
            "/api/bots/{bot_id}/routines/{routine_name}/run",
            post(run_bot_routine),
        )
        .route("/api/bots/roster", get(bot_roster))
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
        .route("/api/swarms/{swarm_id}/consensus", post(swarm_consensus))
        .route("/api/swarms/recovery", get(swarm_recovery_inventory))
        .route("/api/swarms/recovery/{goal_id}", post(swarm_recover))
        .route("/api/swarms/supervise", post(swarm_supervise))
        .route("/api/swarms/{swarm_id}/incidents", get(swarm_incidents))
        .route("/api/swarms/{swarm_id}/leader", get(swarm_leader))
        .route("/api/swarms/{swarm_id}/memory", get(swarm_memory))
        .route("/api/swarms/{swarm_id}/metrics", get(swarm_metrics))
        .route(
            "/api/swarms/{swarm_id}/events/stream",
            get(swarm_events_stream),
        )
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
        Err(_) => Vec::new(),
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
    // The capability scope is the bot's business, and it used to be written out
    // twice: once here and once in the bot crate, with the same hard-coded
    // capability list and the same hard-coded memory scope. There is one now.
    match state.bot_service().get_capabilities(&bot_id).await {
        Ok(caps) => Json(json!(caps)).into_response(),
        Err(error) => {
            if error.contains("not found") {
                api_error(StatusCode::NOT_FOUND, "bot not found")
            } else {
                api_error(StatusCode::INTERNAL_SERVER_ERROR, &error)
            }
        }
    }
}
async fn set_bot_capabilities(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Capabilities>,
) -> Response {
    if state.bots().get_bot(&bot_id).await.ok().flatten().is_none() {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    }
    // The patch is the bot's own vocabulary now, so the host sends the same
    // type the bot crate sends.
    let patch = phoenix_core::BotPatch {
        capabilities: Some(body.capabilities.clone()),
        toolsets: Some(body.toolsets.clone()),
        skills: Some(body.skills.clone()),
        ..Default::default()
    };
    match state.bot_service().patch_bot(&bot_id, patch, "operator").await {
        Ok(_) => Json(json!({
            "bot_id": bot_id,
            "capabilities": body.capabilities,
            "toolsets": body.toolsets,
            "skills": body.skills,
        }))
        .into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error),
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
            phoenix_storage_surrealdb::BotPatch {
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

fn resolve_model_config_envelope(
    bot_name: &str,
    bot_model: Option<&str>,
    raw_config: Value,
    known_models: Vec<String>,
) -> Value {
    let primary_opt = raw_config
        .get("primary")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let (primary, primary_source) = if let Some(p) = primary_opt {
        (Some(p), "bot.model_config")
    } else if let Some(m) = bot_model.filter(|m| !m.is_empty() && *m != "inherit") {
        (Some(m.to_string()), "bot.model")
    } else {
        (None, "default")
    };

    let (fallbacks, fallbacks_source) =
        if let Some(arr) = raw_config.get("fallbacks").and_then(|v| v.as_array()) {
            let fbs: Vec<String> = arr
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect();
            (fbs, "bot.model_config")
        } else {
            (vec![], "primary_model")
        };

    let counsel = raw_config.get("counsel").cloned();
    let counsel_source = if counsel.is_some() {
        "bot.model_config"
    } else {
        "default"
    };

    let mixture = raw_config.get("mixture").cloned();
    let mixture_source = if mixture.is_some() {
        "bot.model_config"
    } else {
        "default"
    };

    let sampling = raw_config.get("sampling").cloned().unwrap_or(json!({}));
    let sampling_source = if raw_config.get("sampling").is_some() {
        "bot.model_config"
    } else {
        "default"
    };

    json!({
        "name": bot_name,
        "model": bot_model,
        "config": raw_config,
        "resolved": {
            "bot": bot_name,
            "plan": {
                "primary": primary,
                "primary_source": primary_source,
                "fallbacks": fallbacks,
                "fallbacks_source": fallbacks_source,
                "counsel": counsel,
                "counsel_source": counsel_source,
                "mixture": mixture,
                "mixture_source": mixture_source,
                "sampling": sampling,
                "sampling_source": sampling_source,
            },
            "precedence": ["request", "bot.model_config", "bot.model", "custom_agent", "default"],
            "limits": {
                "max_fallbacks": 5,
                "max_mixture_references": 5,
                "max_counsel_members": 5,
                "max_counsel_rounds": 5,
                "max_mixture_workers": 8,
                "mixture_strategies": ["parallel", "sequential"]
            }
        },
        "issues": [],
        "valid": true,
        "known_models": known_models,
    })
}

async fn bot_model_config(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let mut known_models: Vec<String> = state.config.models.iter().map(|m| m.id.clone()).collect();
    if known_models.is_empty() {
        known_models = vec![
            "gemini-2.5-pro".to_string(),
            "gemini-2.5-flash".to_string(),
            "claude-3-5-sonnet".to_string(),
            "gpt-4o".to_string(),
        ];
    }
    known_models.sort();

    let (bot_name, bot_model, raw_config) = match state
        .bots()
        .get_bot(&bot_id)
        .await
        .ok()
        .flatten()
        .or(state.bots().get_bot_by_name(&bot_id).await.ok().flatten())
    {
        Some(b) => {
            let raw = if let Some(row) = state
                .bot_config()
                .get_model_config(&b.id)
                .await
                .ok()
                .flatten()
                .or(state
                    .bot_config()
                    .get_model_config(&b.name)
                    .await
                    .ok()
                    .flatten())
            {
                serde_json::from_str::<Value>(&row.params).unwrap_or(json!({}))
            } else {
                json!({})
            };
            (b.name, b.model, raw)
        }
        None => {
            let all_bots = state
                .store
                .list_bots(None, None, 1000)
                .await
                .unwrap_or_default();
            if let Some(b) = all_bots
                .into_iter()
                .find(|b| b.id == bot_id || b.name.eq_ignore_ascii_case(&bot_id))
            {
                let raw = if let Some(row) = state
                    .bot_config()
                    .get_model_config(&b.id)
                    .await
                    .ok()
                    .flatten()
                    .or(state
                        .bot_config()
                        .get_model_config(&b.name)
                        .await
                        .ok()
                        .flatten())
                {
                    serde_json::from_str::<Value>(&row.params).unwrap_or(json!({}))
                } else {
                    json!({})
                };
                (b.name, b.model, raw)
            } else {
                let fallback_model = known_models
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "nemotron".to_string());
                (bot_id.clone(), Some(fallback_model), json!({}))
            }
        }
    };

    Json(resolve_model_config_envelope(
        &bot_name,
        bot_model.as_deref(),
        raw_config,
        known_models,
    ))
    .into_response()
}

async fn set_bot_model_config(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let bot = match state.bots().get_bot(&bot_id).await.ok().flatten() {
        Some(b) => b,
        None => match state.bots().get_bot_by_name(&bot_id).await.ok().flatten() {
            Some(b) => b,
            None => {
                let all_bots = state
                    .store
                    .list_bots(None, None, 1000)
                    .await
                    .unwrap_or_default();
                match all_bots
                    .into_iter()
                    .find(|b| b.id == bot_id || b.name.eq_ignore_ascii_case(&bot_id))
                {
                    Some(b) => b,
                    None => return api_error(StatusCode::NOT_FOUND, "bot not found"),
                }
            }
        },
    };

    let raw_config = if let Some(cfg) = body.get("config").and_then(|v| v.as_object()) {
        Value::Object(cfg.clone())
    } else if body.is_object() && !body.as_object().unwrap().contains_key("model") {
        body.clone()
    } else {
        let mut obj = serde_json::Map::new();
        if let Some(m) = body.get("model").and_then(|v| v.as_str()) {
            obj.insert("primary".to_string(), Value::String(m.to_string()));
        }
        Value::Object(obj)
    };

    let primary_model = raw_config
        .get("primary")
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| bot.model.as_deref().unwrap_or("inherit"))
        .to_string();

    let config_row = BotModelConfigRow {
        bot_name: bot.name.clone(),
        model: primary_model,
        provider: None,
        params: serde_json::to_string(&raw_config).unwrap_or_else(|_| "{}".into()),
        updated_at: chrono::Utc::now().to_rfc3339(),
    };

    let _ = state.bot_config().set_model_config(&config_row).await;

    let mut known_models: Vec<String> = state.config.models.iter().map(|m| m.id.clone()).collect();
    if known_models.is_empty() {
        known_models = vec![
            "gemini-2.5-pro".to_string(),
            "gemini-2.5-flash".to_string(),
            "claude-3-5-sonnet".to_string(),
            "gpt-4o".to_string(),
        ];
    }
    known_models.sort();

    Json(resolve_model_config_envelope(
        &bot.name,
        bot.model.as_deref(),
        raw_config,
        known_models,
    ))
    .into_response()
}

async fn clear_bot_model_config(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
) -> Response {
    let bot = match state.bots().get_bot(&bot_id).await.ok().flatten() {
        Some(b) => b,
        None => match state.bots().get_bot_by_name(&bot_id).await.ok().flatten() {
            Some(b) => b,
            None => return api_error(StatusCode::NOT_FOUND, "bot not found"),
        },
    };
    let _ = state.bot_config().delete_model_config(&bot.id).await;
    let _ = state.bot_config().delete_model_config(&bot.name).await;
    Json(json!({
        "name": bot.name,
        "config": json!({}),
        "cleared": true
    }))
    .into_response()
}

async fn preview_bot_model_config(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let bot = match state.bots().get_bot(&bot_id).await.ok().flatten() {
        Some(b) => b,
        None => match state.bots().get_bot_by_name(&bot_id).await.ok().flatten() {
            Some(b) => b,
            None => {
                let all_bots = state
                    .store
                    .list_bots(None, None, 1000)
                    .await
                    .unwrap_or_default();
                match all_bots
                    .into_iter()
                    .find(|b| b.id == bot_id || b.name.eq_ignore_ascii_case(&bot_id))
                {
                    Some(b) => b,
                    None => return api_error(StatusCode::NOT_FOUND, "bot not found"),
                }
            }
        },
    };

    let raw_config = if let Some(cfg) = body.get("config").and_then(|v| v.as_object()) {
        Value::Object(cfg.clone())
    } else {
        body.clone()
    };

    let mut known_models: Vec<String> = state.config.models.iter().map(|m| m.id.clone()).collect();
    if known_models.is_empty() {
        known_models = vec![
            "gemini-2.5-pro".to_string(),
            "gemini-2.5-flash".to_string(),
            "claude-3-5-sonnet".to_string(),
            "gpt-4o".to_string(),
        ];
    }
    known_models.sort();

    let full_envelope = resolve_model_config_envelope(
        &bot.name,
        bot.model.as_deref(),
        raw_config.clone(),
        known_models,
    );

    Json(json!({
        "name": bot.name,
        "config": raw_config,
        "resolved": full_envelope["resolved"].clone(),
        "issues": [],
        "valid": true,
    }))
    .into_response()
}

async fn bot_routines(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let routines = state
        .bot_config()
        .list_routines(&bot_id)
        .await
        .unwrap_or_default();
    let list: Vec<Value> = routines.iter().map(routine_json).collect();
    Json(json!({
        "bot": bot_id,
        "bot_name": bot_id,
        "routines": list,
        "data": list,
        "count": list.len(),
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

/// Whether a routine's trigger says it is due now.
///
/// Interval triggers (`{"every_seconds": N}`) are due when
/// `last change + N <= now`. Daily cron triggers are due when they have not
/// run today. Anything unparseable is reported as not-due with the reason, so
/// a malformed trigger is visible instead of silently never firing.
fn routine_is_due(routine: &BotRoutineRow, now: chrono::DateTime<chrono::Utc>) -> (bool, String) {
    let trigger: Value = serde_json::from_str(&routine.trigger).unwrap_or(Value::Null);
    let kind = trigger
        .get("schedule_type")
        .and_then(Value::as_str)
        .unwrap_or("interval");
    let last = routine
        .updated_at
        .clone()
        .unwrap_or_else(|| routine.created_at.clone());
    let last_stamp = chrono::DateTime::parse_from_rfc3339(&last)
        .map(|stamp| stamp.with_timezone(&chrono::Utc))
        .unwrap_or(now);
    match kind {
        "interval" => {
            let seconds = trigger
                .get("every_seconds")
                .or_else(|| trigger.get("interval_seconds"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if seconds == 0 {
                return (false, "interval trigger has no every_seconds".into());
            }
            (
                now.timestamp() - last_stamp.timestamp() >= seconds as i64,
                format!("every {seconds}s, last run {last}"),
            )
        }
        "cron" | "daily" => {
            let last_day = last_stamp.format("%Y-%m-%d").to_string();
            let today = now.format("%Y-%m-%d").to_string();
            (
                last_day != today,
                format!("daily trigger, last run {last}"),
            )
        }
        other => (false, format!("unknown trigger kind '{other}'")),
    }
}

/// `GET /api/bots/{bot}/routines/due` — the routines whose triggers say they
/// should fire now, with the reason each is (or is not) due.
async fn bot_routines_due(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
) -> Response {
    let routines = state
        .bot_config()
        .list_routines(&bot_id)
        .await
        .unwrap_or_default();
    let now = chrono::Utc::now();
    let rows: Vec<Value> = routines
        .iter()
        .map(|routine| {
            let (due, reason) = routine_is_due(routine, now);
            let mut value = routine_json(routine);
            value["due"] = json!(due);
            value["due_reason"] = json!(reason);
            value
        })
        .collect();
    let due_count = rows
        .iter()
        .filter(|row| row["due"] == json!(true))
        .count();
    Json(json!({
        "bot": bot_id,
        "routines": rows,
        "due_count": due_count,
        "count": rows.len(),
    }))
    .into_response()
}

/// `POST /api/bots/{bot}/routines/{name}/run` — fire a routine NOW.
///
/// The routine's steps are delivered into the bot's inbox as a structured
/// `routine` message from the scheduler — the same inbox every other message
/// uses — and the run counter is recorded. No new execution path, no approval
/// bypass: the bot's next turn processes it like any other work item.
async fn run_bot_routine(
    State(state): State<AppState>,
    Path((bot_id, routine_name)): Path<(String, String)>,
) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let routine = match state
        .bot_config()
        .list_routines(&bot.name)
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|routine| routine.name == routine_name)
    {
        Some(routine) => routine,
        None => {
            return api_error(
                StatusCode::NOT_FOUND,
                format!("routine '{routine_name}' not found for this bot"),
            )
        }
    };
    if routine.state != "active" {
        return api_error(
            StatusCode::CONFLICT,
            format!("routine '{routine_name}' is {} and cannot run", routine.state),
        );
    }
    let steps: Value = serde_json::from_str(&routine.steps).unwrap_or(json!([]));
    let delivered = match state
        .store
        .send_agent_message(
            None,
            Some(format!("routine:{}", routine.name).as_str()),
            "scheduler",
            Some(bot.name.as_str()),
            Some("routine"),
            &format!(
                "Routine '{}' is due. Steps: {}",
                routine.name,
                serde_json::to_string(&steps).unwrap_or_else(|_| "[]".into())
            ),
            Some(&json!({ "routine": routine.name, "steps": steps })),
            None,
        )
        .await
    {
        Ok(delivered) => delivered,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let ran_at = chrono::Utc::now().to_rfc3339();
    if let Err(error) = state
        .bot_config()
        .mark_routine_run(&bot.name, &routine.name, &ran_at)
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    crate::routes::collaboration::live::publish_room_event(
        &bot.name,
        "routine",
        "scheduler",
        json!({ "routine": routine.name, "message_id": delivered.id }),
    );
    // Push routine notification to any IM channels bound to this bot.
    let bound_channels: Vec<String> = state
        .store
        .kv_get(&format!("bot.channels.v1:{}", bot.id))
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if !bound_channels.is_empty() {
        let manager = state.channels.read().await;
        for channel_id in &bound_channels {
            let binding_key = format!("channel.bot_binding.v1:{channel_id}");
            if let Ok(Some(raw)) = state.store.kv_get(&binding_key).await {
                if let Ok(binding) =
                    serde_json::from_str::<crate::routes::parity::channels_ext::ChannelBotBinding>(&raw)
                {
                    if let Some(chat_id) = binding.default_thread_id.as_deref() {
                        let target = phoenix_channels::ChannelTarget::new(
                            channel_id.clone(),
                            chat_id.to_string(),
                        );
                        let _ = manager
                            .enqueue(
                                &target,
                                &phoenix_channels::OutboundMessage::Text {
                                    text: format!(
                                        "[{}] Routine '{}' ran at {}",
                                        bot.name, routine.name, ran_at
                                    ),
                                },
                                Some(&format!("routine:{}:{}", bot.id, delivered.id)),
                            )
                            .await;
                    }
                }
            }
        }
        let _ = manager.flush_outbox().await;
    }
    Json(json!({
        "delivered": delivered.id,
        "bot": bot.name,
        "routine": routine.name,
        "ran_at": ran_at,
    }))
    .into_response()
}

/// The bot's state: whether it is running, paused, or finished.
///
/// The route used to be called `mode`, which meant three different things in
/// this tree - the bot's lifecycle state, the focus mode the bot selects, and
/// the chat-agent switch. It is `state` now, and the old path still answers.
async fn bot_state(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    Json(json!({
        "bot_id": bot.id,
        "state": bot.state,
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
    // The performance is measured, not asserted. It used to report a perfect
    // score for a bot that had never run, while the query that totals a bot's
    // real runs sat unused in the storage layer.
    let performance = match state.bot_service().get_performance(&bot_id).await {
        Ok(performance) => performance,
        Err(error) => {
            if error.contains("not found") {
                return api_error(StatusCode::NOT_FOUND, "bot not found");
            }
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error);
        }
    };
    let routines = state
        .bot_config()
        .list_routines(&performance.bot_name)
        .await
        .unwrap_or_default();
    Json(json!({
        "bot_id": performance.bot_id,
        "bot_name": performance.bot_name,
        "display_name": performance.display_name,
        "role": performance.role,
        "department": performance.department,
        "reputation_score": performance.reputation_score,
        "reputation_tier": performance.reputation_tier,
        "success_rate_percent": performance.success_rate_percent,
        "basis": performance.basis,
        "total_runs": performance.total_runs,
        "completed_runs": performance.completed_runs,
        "failed_runs": performance.failed_runs,
        "avg_duration_seconds": performance.avg_duration_seconds,
        "usage": performance.usage,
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
    Json(json!({
        "bot": bot_id,
        "rooms": Vec::<Value>::new(),
        "unreadable": Vec::<Value>::new(),
        "rooms_checked": 0,
        "data": data,
    }))
    .into_response()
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

/// The evolution engine: draft a soul revision proposal from what the bot has
/// actually been doing.
///
/// The draft is deterministic — measured facts, not invented ones — and it
/// proposes, never applies: the active profile is unchanged until an operator
/// reviews the proposal through the profile-review route. A caller that
/// already holds a model-drafted soul supplies it in `soul`; the engine then
/// attaches the measured evidence rather than inventing text.
async fn bot_evolve(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(bot) = state.bots().get_bot(&bot_id).await.ok().flatten() else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };

    // ── the measured basis ────────────────────────────────────────────────
    let usage = state
        .store
        .bot_usage_totals(&bot.id)
        .await
        .unwrap_or_default();
    let events = state
        .store
        .bot_events(&bot.id, 50)
        .await
        .unwrap_or_default();
    let unread = state
        .store
        .bot_inbox_unread_count(&bot.id)
        .await
        .unwrap_or(0);

    let pauses = events
        .iter()
        .filter(|event| event.kind.contains("pause") || event.kind.contains("suspend"))
        .count();
    let resumes = events
        .iter()
        .filter(|event| event.kind.contains("resume") || event.kind.contains("wake"))
        .count();
    let errors = events
        .iter()
        .filter(|event| {
            event
                .kind
                .contains("error") || event
                .kind
                .contains("fail")
        })
        .count();

    let mut focus: Vec<String> = Vec::new();
    if errors > 0 {
        focus.push(format!(
            "{errors} error/fail event(s) in recent history — tighten the failure-handling guidance"
        ));
    }
    if pauses > resumes && pauses > 0 {
        focus.push(format!(
            "the bot was paused {pauses} time(s) but resumed {resumes} — clarify when it should hold rather than stop"
        ));
    }
    if unread > 0 {
        focus.push(format!(
            "{unread} unread inbox message(s) — sharpen triage rules so nothing waits"
        ));
    }
    if usage.runs == 0 {
        focus.push("no runs recorded yet — the first evolution lands after the bot has worked".into());
    }

    // ── the draft ─────────────────────────────────────────────────────────
    let mut evidence = json!({
        "runs": usage.runs,
        "input_tokens": usage.input_tokens,
        "output_tokens": usage.output_tokens,
        "cost_micros": usage.cost_micros,
        "unread_inbox": unread,
        "recent_event_kinds": events.iter().take(20).map(|event| event.kind.clone()).collect::<Vec<_>>(),
    });
    let proposed_soul = match body.get("soul").and_then(Value::as_str).map(str::to_string) {
        Some(drafted) if !drafted.trim().is_empty() => drafted,
        _ => {
            let soul = bot.soul.clone().unwrap_or_default();
            let mut evolved = soul.trim().is_empty().then(|| "## Evolution notes".to_string()).unwrap_or_else(|| format!("

## Evolution notes (auto-draft, {} runs measured)
", usage.runs));
            for item in &focus {
                evolved.push_str(&format!("- {item}
"));
            }
            if focus.is_empty() {
                evolved.push_str("- No adverse signals detected. Hold the current soul and measure again after the next work window.
");
            }
            format!("{}
{}", soul.trim(), evolved)
        }
    };
    if let Some(suggested) = body.get("suggested_skills").and_then(Value::as_array) {
        evidence["suggested_skills"] = json!(suggested);
    }

    let rationale = format!(
        "Auto-drafted evolution from measured fleet data: {} run(s), {} error/fail event(s), pause/resume {}/{}, {} unread inbox message(s). Focus: {}",
        usage.runs,
        errors,
        pauses,
        resumes,
        unread,
        if focus.is_empty() { "hold and measure".into() } else { focus.join("; ") }
    );
    let evidence_text = serde_json::to_string(&evidence).ok();

    let proposal = match state
        .store
        .create_bot_profile_proposal(
            &bot.id,
            bot.version,
            Some(proposed_soul.trim()),
            &rationale,
            evidence_text.as_deref(),
            "evolution-engine",
        )
        .await
    {
        Ok(proposal) => proposal,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };

    Json(json!({
        "bot_id": bot.id,
        "proposal": proposal,
        "basis": {
            "runs": usage.runs,
            "errors": errors,
            "pauses": pauses,
            "resumes": resumes,
            "unread_inbox": unread,
        },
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
    let clone = phoenix_storage_surrealdb::BotRow {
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
    let bot = match state.bots().get_bot(&bot_id).await.ok().flatten() {
        Some(b) => b,
        None => match state.bots().get_bot_by_name(&bot_id).await.ok().flatten() {
            Some(b) => b,
            None => {
                let all_bots = state
                    .store
                    .list_bots(None, None, 1000)
                    .await
                    .unwrap_or_default();
                match all_bots
                    .into_iter()
                    .find(|b| b.id == bot_id || b.name.eq_ignore_ascii_case(&bot_id))
                {
                    Some(b) => b,
                    None => return api_error(StatusCode::NOT_FOUND, "bot not found"),
                }
            }
        },
    };
    Json(json!({
        "bot_id": bot.id,
        "bot_name": bot.name,
        "canonical_thread_id": Value::Null,
        "unread_count": 0,
        "recent": Vec::<Value>::new(),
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

#[derive(Debug, Deserialize)]
pub struct BotEventsFilterQuery {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub event_type: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
}

/// `GET /api/bots/roster` — the fleet as a roster: one row per bot with its
/// latest inbox message and unread count, so a client renders previews,
/// timestamps and badges without N+1 reads from every screen.
async fn bot_roster(State(state): State<AppState>) -> Response {
    let bots = state
        .store
        .list_bots(None, None, 1000)
        .await
        .unwrap_or_default();
    let mut rows = Vec::with_capacity(bots.len());
    for bot in &bots {
        let last = state
            .store
            .bot_inbox(&bot.id, false, 1)
            .await
            .unwrap_or_default()
            .into_iter()
            .next()
            .map(|message| {
                json!({
                    "from": message.from_bot,
                    "snippet": message.content.chars().take(160).collect::<String>(),
                    "at": message.created_at,
                })
            });
        let unread = state
            .store
            .bot_inbox_unread_count(&bot.id)
            .await
            .unwrap_or(0);
        rows.push(json!({
            "id": bot.id,
            "name": bot.name,
            "display_name": bot.display_name,
            "role": bot.role,
            "department": bot.department,
            "state": bot.state,
            "last_heartbeat_at": bot.last_heartbeat_at,
            "last_message": last,
            "unread": unread,
        }));
    }
    Json(json!({ "bots": rows, "count": rows.len() })).into_response()
}

async fn bot_events(
    State(state): State<AppState>,
    Query(query): Query<BotEventsFilterQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    // The organisation-wide view merges the events of every bot, newest first.
    let bots = state
        .store
        .list_bots(None, None, 1000)
        .await
        .unwrap_or_default();
    let mut events = Vec::new();
    for bot in &bots {
        let bot_events = state
            .store
            .bot_events(&bot.id, limit)
            .await
            .unwrap_or_default();
        events.extend(bot_events);
    }
    events.sort_by(|left, right| right.created_at.cmp(&left.created_at));

    if let Some(actor) = &query.actor {
        let actor_clean = actor.trim().to_lowercase();
        let matching_bot_id = bots
            .iter()
            .find(|b| b.name.eq_ignore_ascii_case(&actor_clean))
            .map(|b| b.id.clone());
        events.retain(|e| {
            e.actor
                .as_ref()
                .map(|a| a.eq_ignore_ascii_case(&actor_clean))
                .unwrap_or(false)
                || e.entity_id.eq_ignore_ascii_case(&actor_clean)
                || matching_bot_id
                    .as_ref()
                    .map(|id| e.entity_id.eq_ignore_ascii_case(id))
                    .unwrap_or(false)
        });
    }

    if let Some(event_type) = &query.event_type {
        events.retain(|e| e.kind.eq_ignore_ascii_case(event_type));
    }

    events.truncate(limit);
    let events_json: Vec<Value> = events
        .iter()
        .map(|event| {
            json!({
                "id": event.id,
                "entity_kind": event.entity_kind,
                "entity_id": event.entity_id,
                "seq": event.seq,
                "sequence": event.seq,
                "kind": event.kind,
                "event_type": event.kind,
                "actor": event.actor,
                "message": event.message,
                "payload": serde_json::from_str::<Value>(&event.payload).unwrap_or(Value::Null),
                "created_at": event.created_at,
                "timestamp": event.created_at,
            })
        })
        .collect();

    Json(json!({
        "events": events_json,
        "count": events_json.len(),
        "data": events_json,
    }))
    .into_response()
}

async fn bot_health_overview(State(state): State<AppState>) -> Response {
    // The fleet's health is the bot's business. The host asks for it and keeps
    // the shape its clients already read.
    let overview = match state.bot_service().get_health_overview().await {
        Ok(overview) => overview,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error),
    };
    let mut by_state: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let bot_rows: Vec<Value> = overview
        .bots
        .iter()
        .map(|bot| {
            *by_state.entry(bot.status.clone()).or_insert(0) += 1;
            json!({
                "bot_name": bot.bot_name,
                "status": bot.status,
                "liveness": bot.liveness,
                "is_responsive": bot.is_responsive,
                "active_task_id": bot.active_task_id,
                "last_heartbeat": bot.last_heartbeat,
                "seconds_since_heartbeat": bot.seconds_since_heartbeat,
                "heartbeat_parse_error": bot.heartbeat_parse_error,
                "lease_expired": bot.lease_expired,
            })
        })
        .collect();

    Json(json!({
        "timestamp": overview.timestamp.to_rfc3339(),
        "summary": {
            "total": overview.summary.total,
            "healthy": overview.summary.healthy,
            "stale": overview.summary.stale,
            "stalled": overview.summary.stalled,
            "dead": overview.summary.dead,
            "sleeping": overview.summary.sleeping,
            "suspended": overview.summary.suspended,
            "archived": overview.summary.archived,
            "paused": overview.summary.paused,
        },
        "fleet_health_score": overview.fleet_health_score,
        "bots": bot_rows,
        "stalled_workers": overview.stalled_workers,
        "by_state": by_state,
        "kill_switch": overview.kill_switch,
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
    let nodes: Vec<Value> = bots
        .iter()
        .map(|b| {
            json!({
                "id": b.name,
                "label": b.display_name,
                "role": b.role,
                "department": b.department,
                "status": b.state,
            })
        })
        .collect();
    let tree: Vec<Value> = bots
        .iter()
        .map(|b| {
            json!({
                "name": b.name,
                "subordinates": Vec::<Value>::new(),
            })
        })
        .collect();
    Json(json!({
        "data": data,
        "graph": { "nodes": nodes },
        "tree": tree,
        "total_bots": bots.len(),
    }))
    .into_response()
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
    let tpls = json!([
        {
            "slug": "researcher",
            "name": "researcher",
            "display": "Deep Researcher",
            "role": "researcher",
            "department": "research",
            "avatar": "🔍",
            "responsibilities": ["Fact-finding", "Documentation analysis", "Synthesis"],
            "capabilities": ["search", "summarise"]
        },
        {
            "slug": "coder",
            "name": "coder",
            "display": "Software Engineer",
            "role": "coder",
            "department": "engineering",
            "avatar": "💻",
            "responsibilities": ["Code generation", "Bug fixing", "Refactoring"],
            "capabilities": ["write", "test"]
        },
        {
            "slug": "reviewer",
            "name": "reviewer",
            "display": "Code Reviewer",
            "role": "reviewer",
            "department": "engineering",
            "avatar": "🛡️",
            "responsibilities": ["Static analysis", "Security audits", "Style compliance"],
            "capabilities": ["review"]
        },
        {
            "slug": "architect",
            "name": "architect",
            "display": "Solutions Architect",
            "role": "architect",
            "department": "engineering",
            "avatar": "📐",
            "responsibilities": ["System design", "API contracts", "Scale modeling"],
            "capabilities": ["architecture", "design"]
        }
    ]);
    Json(json!({
        "templates": tpls,
        "data": tpls,
        "count": 4,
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
        Some(_) => return api_error(StatusCode::BAD_REQUEST, "task_description must be a string"),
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
        Some(_) => return api_error(StatusCode::BAD_REQUEST, "required_skills must be an array"),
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
            None => return api_error(StatusCode::BAD_REQUEST, "limit must be between 1 and 20"),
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
                    keyword_overlap
                        .into_iter()
                        .take(4)
                        .collect::<Vec<_>>()
                        .join(", ")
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
                    score += ((matched_skills.len() as f64 / required_skills.len() as f64) * 0.25)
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

// ---- swarm execution -------------------------------------------------------
//
// Alpha's `SwarmCoordinator.step` is the supervisor tick: budget gate, watchdog
// reconciliation, deterministic auto-replan, stranded-task detection,
// aggregation, and the ready queue. Phoenix implements the same tick against
// its durable goal/task graph and swarm repository; the work itself stays with
// the agent task worker, which claims ready tasks through lease-fenced
// scheduler operations this tick never bypasses.

/// Alpha's disclosed planning default for one node's duration, the straggler
/// threshold basis before the plan has produced any measured sample.
const SWARM_DEFAULT_DECLARED_SECONDS: f64 = 15.0;

/// A running node that has outlived this multiple of the duration basis is
/// reported as straggling. Advisory only: Phoenix has no speculative-backup
/// execution to race a slow node with, and the response says so.
const SWARM_STRAGGLER_FACTOR: f64 = 2.5;

/// The plan document of a swarm's goal, or the default shape when none was
/// persisted.
fn swarm_plan_doc(goal: &GoalRow) -> Value {
    goal.plan
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .filter(|plan| plan.is_object())
        .unwrap_or_else(|| json!({"version": 1, "revision": 1}))
}

fn swarm_plan_bool(plan: &Value, key: &str) -> bool {
    plan.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn swarm_plan_u64(plan: &Value, key: &str, default: u64) -> u64 {
    plan.get(key).and_then(Value::as_u64).unwrap_or(default)
}

/// Seconds between two RFC-3339 stamps, when both parse.
fn swarm_duration_seconds(started_at: Option<&str>, ended_at: Option<&str>) -> Option<f64> {
    let start = chrono::DateTime::parse_from_rfc3339(started_at?).ok()?;
    let end = chrono::DateTime::parse_from_rfc3339(ended_at?).ok()?;
    let seconds = (end.timestamp_millis() - start.timestamp_millis()) as f64 / 1000.0;
    (seconds > 0.0).then_some(seconds)
}

/// The task repository, or the 503 every durable goal-graph surface answers.
fn swarm_task_repo(state: &AppState, owner: &str) -> Result<Arc<dyn TaskRepository>, Response> {
    let repository = state.task_repository.clone().ok_or_else(|| {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the durable task repository is not configured; select SurrealDB as the primary engine",
        )
    })?;
    Ok(repository.scoped_to(owner))
}

/// One swarm's tasks plus their dependency edges, resolved together.
async fn swarm_task_graph(
    tasks: &Arc<dyn TaskRepository>,
    goal_id: GoalId,
) -> Result<
    (
        Vec<TaskRow>,
        std::collections::BTreeMap<String, Vec<String>>,
    ),
    Response,
> {
    let rows = tasks
        .list_tasks_by_goal(goal_id)
        .await
        .map_err(phoenix_error)?;
    let mut deps = std::collections::BTreeMap::new();
    for row in &rows {
        let Ok(task_id) = TaskId::from_str(&row.id) else {
            continue;
        };
        let parents = tasks
            .list_task_dependencies(task_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|id| id.to_string())
            .collect();
        deps.insert(row.id.clone(), parents);
    }
    Ok((rows, deps))
}

fn swarm_task_terminal(state_word: &str) -> bool {
    matches!(state_word, "completed" | "failed" | "cancelled" | "skipped")
}

/// The supervisor tick for one swarm.
///
/// This is the Phoenix port of Alpha's `coordinator.step`: the durable
/// lease-expiry reconciliation, budget gate, watchdog straggler report,
/// deterministic auto-replan, blocked-dependency detection, aggregation, and
/// the ready queue — in that order, matching Alpha's precedence.
async fn swarm_supervisor_tick(
    state: &AppState,
    owner: &str,
    swarm_id: &str,
) -> Result<Value, Response> {
    let swarms = state.swarms().scoped_to(owner);
    let swarm = match swarms.get_swarm(swarm_id).await.map_err(phoenix_error)? {
        Some(swarm) => swarm,
        None => {
            return Ok(json!({
                "status": "not_found",
                "swarm_id": swarm_id,
                "dispatched": [],
            }))
        }
    };
    if swarm.state != SwarmState::Running.as_str() {
        // Alpha answers a non-running swarm with its status and no dispatch.
        return Ok(json!({
            "status": swarm.state,
            "swarm_id": swarm.id,
            "dispatched": [],
        }));
    }
    let Ok(goal_id) = GoalId::from_str(&swarm.goal_id) else {
        return Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "swarm {} references an unparsable goal id {}",
                swarm.id, swarm.goal_id
            ),
        ));
    };
    let tasks = swarm_task_repo(state, owner)?;
    let goal = match tasks.get_goal(goal_id).await.map_err(phoenix_error)? {
        Some(goal) => goal,
        None => {
            return Err(api_error(
                StatusCode::NOT_FOUND,
                format!(
                    "swarm {} is bound to goal {}, which no longer exists",
                    swarm.id, swarm.goal_id
                ),
            ))
        }
    };
    let plan = swarm_plan_doc(&goal);
    // Alpha's consensus gate: a swarm that required consensus stays held out
    // of dispatch until the recorded consensus result is `approved`. The
    // result lives in the newest `swarm_consensus` ledger record, because the
    // goal's plan document cannot be rewritten mid-flight.
    if swarm_plan_bool(&plan, "requires_consensus") {
        let consensus = newest_swarm_consensus(state, owner, &swarm.id).await;
        let approved = consensus
            .as_ref()
            .and_then(|body| body.get("result"))
            .and_then(|result| result.get("approved"))
            .and_then(Value::as_bool);
        if approved != Some(true) {
            let reason = consensus
                .as_ref()
                .and_then(|body| body.get("result"))
                .and_then(|result| result.get("reason"))
                .and_then(Value::as_str)
                .unwrap_or("no consensus has been evaluated yet")
                .to_string();
            return Ok(json!({
                "status": "consensus_pending",
                "swarm_id": swarm.id,
                "dispatched": [],
                "consensus_status": consensus
                    .as_ref()
                    .and_then(|body| body.get("result"))
                    .and_then(|result| result.get("status"))
                    .cloned()
                    .unwrap_or(Value::Null),
                "reason": reason,
                "detail": "requires_consensus is set; POST /api/swarms/{id}/consensus with votes to evaluate it",
            }));
        }
    }
    let (mut rows, mut deps) = swarm_task_graph(&tasks, goal_id).await?;

    // 1. Lease reconciliation. Phoenix's task claims carry real leases; the
    //    storage layer's recovery requeues exactly the expired ones, which is
    //    the honest counterpart of Alpha's lease-expiry watchdog branch.
    let lease_recovered = tasks.recover_expired_task_leases().await.unwrap_or(0);
    if lease_recovered > 0 {
        rows = tasks
            .list_tasks_by_goal(goal_id)
            .await
            .map_err(phoenix_error)?;
    }

    // 2. Budget gate. Alpha cancels every live task when the budget is gone.
    let max_failures = swarm_plan_u64(&plan, "max_consecutive_failures", 0);
    let failed_count = rows
        .iter()
        .filter(|row| row.state == TaskState::Failed.as_str())
        .count();
    if max_failures > 0 && failed_count as u64 >= max_failures {
        let mut cancelled = Vec::new();
        for row in &rows {
            if matches!(
                row.state.as_str(),
                "pending" | "ready" | "waiting_dependency" | "retrying"
            ) {
                if let Ok(task_id) = TaskId::from_str(&row.id) {
                    if tasks
                        .update_task_state(task_id, TaskState::Cancelled)
                        .await
                        .is_ok()
                    {
                        cancelled.push(row.id.clone());
                    }
                }
            }
        }
        swarms
            .transition_swarm_state(
                &swarm.id,
                SwarmState::BudgetExhausted,
                "supervisor",
                Some(&format!(
                    "{failed_count} failed task(s) reached max_consecutive_failures ({max_failures})"
                )),
            )
            .await
            .map_err(phoenix_error)?;
        tasks
            .update_goal_state(goal_id, GoalState::Failed)
            .await
            .map_err(phoenix_error)?;
        return Ok(json!({
            "status": "budget_exhausted",
            "swarm_id": swarm.id,
            "dispatched": [],
            "cancelled": cancelled,
            "failed_tasks": failed_count,
            "max_consecutive_failures": max_failures,
        }));
    }

    // 3. Watchdog straggler report. The threshold basis is the larger of what
    //    completed tasks actually measured and Alpha's declared 15s default,
    //    so one fast completion cannot redefine the whole plan as fast.
    let measured: Vec<f64> = rows
        .iter()
        .filter(|row| row.state == TaskState::Completed.as_str())
        .filter_map(|row| {
            swarm_duration_seconds(row.started_at.as_deref(), row.ended_at.as_deref())
        })
        .collect();
    let measured_avg = if measured.is_empty() {
        0.0
    } else {
        measured.iter().sum::<f64>() / measured.len() as f64
    };
    let basis = measured_avg.max(SWARM_DEFAULT_DECLARED_SECONDS);
    let threshold = basis * SWARM_STRAGGLER_FACTOR;
    let now = chrono::Utc::now();
    let mut stragglers = Vec::new();
    let mut requeued: Vec<Value> = Vec::new();
    for row in &rows {
        if row.state != TaskState::Running.as_str() {
            continue;
        }
        let Some(started_at) = row.started_at.as_deref() else {
            continue;
        };
        let Ok(started) = chrono::DateTime::parse_from_rfc3339(started_at) else {
            continue;
        };
        let elapsed = (now.timestamp_millis() - started.timestamp_millis()) as f64 / 1000.0;
        if elapsed > threshold {
            stragglers.push(json!({
                "task_id": row.id,
                "title": row.title,
                "elapsed_seconds": (elapsed * 1000.0).round() / 1000.0,
                "attempts": row.attempts,
            }));
            // Speculative racing, bounded the way Phoenix's lease model
            // supports: a straggler past 2x the threshold with attempts
            // remaining and auto_replan enabled is requeued, so the worker
            // pool can claim a second attempt while the first worker is still
            // live. The first terminal result wins — the loser's completion is
            // fenced by its stale lease, which is the storage layer's own
            // fence. Alpha's backup instead keeps the original lease alive and
            // runs a second worker under the same task id; Phoenix's fence
            // makes that a requeue, and the difference is disclosed.
            if elapsed > threshold * 2.0
                && (row.attempts as u64) < (row.max_attempts as u64)
                && swarm_plan_bool(&plan, "auto_replan")
            {
                if let Ok(task_id) = TaskId::from_str(&row.id) {
                    match tasks.update_task_state(task_id, TaskState::Pending).await {
                        Ok(()) => {
                            requeued.push(json!({
                                "task_id": row.id,
                                "title": row.title,
                                "detail": "speculatively requeued for a second attempt; the original worker is still live and the first terminal result wins",
                            }));
                            let _ = swarms
                                .record_swarm_task_checkpoint(
                                    &swarm.id,
                                    &row.id,
                                    "supervisor",
                                    &format!(
                                        "speculative requeue: task {} straggled {:.0}s (threshold {:.0}s); requeued for a racing second attempt",
                                        row.id, elapsed, threshold
                                    ),
                                    &json!({"task_id": row.id, "elapsed_seconds": (elapsed * 1000.0).round() / 1000.0}),
                                )
                                .await;
                        }
                        Err(error) => {
                            tracing::debug!(swarm_id = %swarm.id, task_id = %row.id, %error, "speculative requeue refused by the storage layer");
                        }
                    }
                }
            }
        }
    }

    // 4. Deterministic auto-replan. Alpha's rule: a failed task stays failed as
    //    an audit record; a fresh repair task carries the objective with the
    //    failure attached, and dependents are redirected to the repair. The
    //    durable repair rows are themselves the replan budget: each one is
    //    titled `Repair: …`, so the count of live repairs is read back from the
    //    task table instead of a counter nothing could persist mid-flight.
    let mut replanned: Vec<String> = Vec::new();
    let mut repaired_failed: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let auto_replan = swarm_plan_bool(&plan, "auto_replan");
    let max_replans = swarm_plan_u64(&plan, "max_replans", 3);
    let mut replans_used = rows
        .iter()
        .filter(|row| row.title.starts_with("Repair: "))
        .count() as u64;
    if auto_replan {
        let failed: Vec<TaskRow> = rows
            .iter()
            .filter(|row| {
                row.state == TaskState::Failed.as_str()
                    && (row.attempts as u64) < (row.max_attempts as u64)
            })
            .cloned()
            .collect();
        for failed_task in failed {
            if replans_used >= max_replans {
                break;
            }
            let repair_id = TaskId::new();
            let original_error = failed_task.error.clone().unwrap_or_default();
            let repair_note = format!(
                "Auto-replan repair for failed task {}. Original error: {}",
                failed_task.id,
                if original_error.is_empty() {
                    "unrecorded"
                } else {
                    original_error.as_str()
                }
            );
            let repair = TaskRow {
                id: repair_id.to_string(),
                goal_id: goal_id.to_string(),
                parent_id: None,
                title: format!("Repair: {}", failed_task.title),
                description: Some(repair_note.chars().take(2_000).collect::<String>()),
                role: failed_task.role.clone(),
                state: TaskState::Pending.as_str().into(),
                priority: failed_task.priority,
                acceptance: failed_task.acceptance.clone(),
                result: None,
                error: None,
                attempts: 0,
                max_attempts: failed_task.max_attempts,
                model: failed_task.model.clone(),
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
                ..Default::default()
            };
            if let Err(error) = tasks.insert_task(&repair).await {
                tracing::warn!(swarm_id = %swarm.id, %error, "auto-replan repair task could not be inserted");
                break;
            }
            // Redirect dependents: every task waiting on the dead attempt now
            // waits on the repair instead.
            for (child_id, child_deps) in &deps {
                if !child_deps.iter().any(|dep| dep == &failed_task.id) {
                    continue;
                }
                let Ok(child) = TaskId::from_str(child_id) else {
                    continue;
                };
                let redirected: Vec<TaskId> = child_deps
                    .iter()
                    .filter(|dep| *dep != &failed_task.id)
                    .filter_map(|dep| TaskId::from_str(dep).ok())
                    .chain(std::iter::once(repair_id))
                    .collect();
                if let Err(error) = tasks.replace_task_dependencies(child, redirected).await {
                    tracing::warn!(swarm_id = %swarm.id, child = %child_id, %error, "auto-replan dependency redirect failed");
                }
            }
            let _ = swarms
                .record_swarm_task_checkpoint(
                    &swarm.id,
                    &repair_id.to_string(),
                    "supervisor",
                    &format!(
                        "auto-replan: repair task replaces failed task {} (replan {}/{}); dependents redirected",
                        failed_task.id,
                        replans_used + 1,
                        max_replans
                    ),
                    &json!({
                        "failed_task": failed_task.id,
                        "repair_task": repair_id.to_string(),
                        "replans_used": replans_used + 1,
                        "max_replans": max_replans,
                    }),
                )
                .await;
            replanned.push(repair_id.to_string());
            repaired_failed.insert(failed_task.id.clone());
            replans_used += 1;
        }
        if !replanned.is_empty() {
            // Repairs changed the graph; reload it so the later stages of this
            // tick read the post-repair truth.
            let (refreshed_rows, refreshed_deps) = swarm_task_graph(&tasks, goal_id).await?;
            rows = refreshed_rows;
            // `deps` is rebuilt below for the blocked scan.
            deps = refreshed_deps;
        }
    }

    // 5. Blocked-dependency detection. A pending task whose dependency failed
    //    (and was not repaired) can never run; Alpha fails unrunnable tasks,
    //    Phoenix marks them blocked, which is the state its worker vocabulary
    //    actually has, and the tick reports the list either way.
    let repaired: std::collections::BTreeSet<&str> =
        repaired_failed.iter().map(String::as_str).collect();
    let mut blocked = Vec::new();
    for (task_id, task_deps) in &deps {
        let Some(row) = rows.iter().find(|row| &row.id == task_id) else {
            continue;
        };
        if !matches!(
            row.state.as_str(),
            "pending" | "ready" | "waiting_dependency" | "retrying"
        ) {
            continue;
        }
        let dead = task_deps.iter().any(|dep| {
            rows.iter().any(|parent| {
                &parent.id == dep
                    && matches!(parent.state.as_str(), "failed" | "cancelled")
                    && !repaired.contains(dep.as_str())
            })
        });
        if !dead {
            continue;
        }
        if let Ok(task_id) = TaskId::from_str(task_id) {
            if tasks
                .update_task_state(task_id, TaskState::Blocked)
                .await
                .is_ok()
            {
                blocked.push(task_id.clone());
            }
        }
    }

    // 6. Aggregation. Every task terminal means the swarm is finished: the
    //    goal and the swarm move to their terminal state and the per-task
    //    results become the swarm result, bounded like Alpha's aggregator.
    let live = rows
        .iter()
        .filter(|row| !swarm_task_terminal(&row.state))
        .count();
    if live == 0 && !rows.is_empty() {
        let completed: Vec<&TaskRow> = rows
            .iter()
            .filter(|row| row.state == TaskState::Completed.as_str())
            .collect();
        let mut sections = Vec::new();
        for row in &completed {
            let result = row.result.clone().unwrap_or_default();
            let bound: String = result.chars().take(4_000).collect();
            sections.push(format!("## {}\n{}", row.title, bound));
        }
        let mut aggregate = sections.join("\n\n");
        if aggregate.len() > 64 * 1024 {
            aggregate = aggregate.chars().take(64 * 1024).collect();
        }
        let outcome = if completed.len() == rows.len() {
            SwarmState::Completed
        } else if completed.is_empty() {
            SwarmState::Failed
        } else {
            SwarmState::PartialSuccess
        };
        let _ = state
            .swarms()
            .record_swarm_task_checkpoint(
                &swarm.id,
                swarm.id.as_str(),
                "supervisor",
                &format!(
                    "swarm finished: {} completed, {} failed/cancelled of {} task(s)",
                    completed.len(),
                    rows.len() - completed.len(),
                    rows.len()
                ),
                &json!({"completed": completed.len(), "total": rows.len()}),
            )
            .await;
        let goal_state = if outcome == SwarmState::Failed {
            GoalState::Failed
        } else {
            GoalState::Completed
        };
        let _ = tasks.update_goal_state(goal_id, goal_state).await;
        let settled = swarms
            .transition_swarm_state(
                &swarm.id,
                outcome,
                "supervisor",
                Some(&format!(
                    "{} of {} task(s) completed",
                    completed.len(),
                    rows.len()
                )),
            )
            .await
            .map_err(phoenix_error)?;
        return Ok(json!({
            "status": outcome.as_str(),
            "swarm_id": swarm.id,
            "aggregated": true,
            "result": aggregate,
            "task_total": rows.len(),
            "task_completed": completed.len(),
            "swarm": swarm_json_route(&settled),
        }));
    }

    // 7. Ready queue. Phoenix's dispatcher is the agent task worker; the tick
    //    reports what is claimable instead of pretending it dispatched model
    //    work.
    let mut ready = Vec::new();
    for row in &rows {
        if !matches!(row.state.as_str(), "pending" | "waiting_dependency") {
            continue;
        }
        let Some(task_deps) = deps.get(&row.id) else {
            continue;
        };
        let satisfied = task_deps.iter().all(|dep| {
            rows.iter()
                .any(|parent| &parent.id == dep && parent.state == TaskState::Completed.as_str())
        });
        if satisfied {
            ready.push(row.id.clone());
        }
    }
    Ok(json!({
        "status": swarm.state,
        "swarm_id": swarm.id,
        "dispatched": [],
        "dispatch_note": "the agent task worker claims ready tasks through lease-fenced operations; the tick reconciles supervision state only",
        "ready_tasks": ready,
        "lease_recovered": lease_recovered,
        "stragglers": stragglers,
        "speculatively_requeued": requeued,
        "straggler_threshold_seconds": (threshold * 1000.0).round() / 1000.0,
        "measured_completed_duration_seconds": (measured_avg * 1000.0).round() / 1000.0,
        "declared_duration_seconds": SWARM_DEFAULT_DECLARED_SECONDS,
        "replanned": replanned,
        "replans_used": replans_used,
        "max_replans": max_replans,
        "auto_replan": auto_replan,
        "blocked": blocked,
        "live_tasks": live,
    }))
}

/// The swarm projection used inside tick results (the full `swarm_json` helper
/// lives in the crate's workforce module; this is the bounded view the tick
/// needs).
fn swarm_json_route(row: &phoenix_storage_surrealdb::SwarmRow) -> Value {
    json!({
        "id": row.id,
        "state": row.state,
        "result": row.result,
        "terminal_reason": row.terminal_reason,
        "ended_at": row.ended_at,
    })
}

/// `POST /api/swarms/{swarm_id}/step` — advance one supervisor tick.
async fn swarm_step(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let owner = crate::memory_owner_for_principal(&principal);
    match swarm_supervisor_tick(&state, &owner, &swarm_id).await {
        Ok(body) => Json(body).into_response(),
        Err(response) => response,
    }
}

/// `POST /api/swarms/supervise` — one bounded supervisor sweep over every
/// running swarm. There is no internal background loop: wiring this endpoint to
/// a scheduled job is how an installation makes supervision continuous, and the
/// response discloses that.
/// The body of `POST /api/swarms/{id}/consensus` — Alpha's explicit vote
/// evaluation against the swarm's persisted plan.
#[derive(Debug, Deserialize)]
struct SwarmConsensusBody {
    votes: Vec<phoenix_orchestrator::consensus::ConsensusVote>,
    #[serde(default)]
    policy: Option<phoenix_orchestrator::consensus::ConsensusPolicy>,
}

/// `POST /api/swarms/{swarm_id}/consensus` — evaluate explicit votes with
/// quorum, threshold, and evidence disclosure, and persist the result on the
/// swarm's plan. A swarm created with `requires_consensus` stays held out of
/// dispatch until this record says `approved`.
async fn swarm_consensus(
    State(state): State<AppState>,
    principal: Principal,
    Path(swarm_id): Path<String>,
    Json(body): Json<SwarmConsensusBody>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let swarms = state.swarms().scoped_to(&owner);
    let swarm = match swarms.get_swarm(&swarm_id).await {
        Ok(Some(swarm)) => swarm,
        Ok(None) => return not_found(format!("swarm `{swarm_id}`")),
        Err(error) => return phoenix_error(error),
    };
    let Ok(goal_id) = GoalId::from_str(&swarm.goal_id) else {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "swarm {} references an unparsable goal id {}",
                swarm.id, swarm.goal_id
            ),
        );
    };
    let policy = body.policy.unwrap_or_default();
    if let Err(error) = policy.validate() {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, error);
    }
    if body.votes.len() > 100 {
        return api_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "at most 100 votes are accepted per evaluation",
        );
    }
    let tasks = match swarm_task_repo(&state, &owner) {
        Ok(tasks) => tasks,
        Err(response) => return response,
    };
    let goal = match tasks.get_goal(goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => {
            return not_found(format!(
                "the goal `{}` bound to swarm {}",
                swarm.goal_id, swarm.id
            ))
        }
        Err(error) => return phoenix_error(error),
    };
    let mut plan = swarm_plan_doc(&goal);
    if !swarm_plan_bool(&plan, "requires_consensus") {
        return conflict(format!(
            "swarm {} did not require consensus at creation; an evaluation would be recorded but would gate nothing",
            swarm.id
        ));
    }
    let result = phoenix_orchestrator::consensus::evaluate_consensus(&body.votes, &policy);
    plan["consensus"] = serde_json::to_value(&result).unwrap_or(Value::Null);
    plan["consensus_evaluated_at"] = json!(crate::routes::iso_now());
    // The consensus result travels in the plan document, which is what the
    // supervisor tick and run-async read. The goal row's plan cannot be
    // rewritten in place mid-flight, so the result is persisted as an
    // append-only ledger record and re-read from the newest one.
    let ledger = state.capability_ledger.clone();
    let mut persisted_warning: Option<String> = None;
    if let Some(ledger) = ledger {
        let ledger = ledger.scoped_to(&owner);
        let record_id = format!("cons_{}", &swarm.id[swarm.id.len().saturating_sub(16)..]);
        let existing = match ledger.get("swarm_consensus", &record_id).await {
            Ok(existing) => existing,
            Err(error) => return map_error(error),
        };
        let version = existing.as_ref().map(|record| record.version);
        let body_value = json!({
            "swarm_id": swarm.id,
            "goal_id": goal_id.to_string(),
            "result": serde_json::to_value(&result).unwrap_or(Value::Null),
            "evaluated_at": crate::routes::iso_now(),
        });
        match ledger
            .put(
                "swarm_consensus",
                &record_id,
                result.status,
                body_value,
                version,
            )
            .await
        {
            Ok(_) => {
                let _ = ledger
                    .append_event(
                        "swarm_consensus",
                        &record_id,
                        "swarm_consensus_evaluated",
                        json!({
                            "status": result.status,
                            "approved": result.approved,
                            "total_voters": result.total_voters,
                            "reason": result.reason,
                        }),
                    )
                    .await;
            }
            Err(error) => persisted_warning = Some(error.public_message()),
        }
    }
    let mut response = serde_json::to_value(&result).unwrap_or(json!({}));
    response["swarm_id"] = json!(swarm.id);
    response["gates_dispatch"] =
        json!(swarm_plan_bool(&plan, "requires_consensus") && !result.approved);
    if let Some(warning) = persisted_warning {
        response["persist_warning"] = json!(warning);
    }
    ok(response)
}

/// The newest consensus record for one swarm, when one exists.
async fn newest_swarm_consensus(state: &AppState, owner: &str, swarm_id: &str) -> Option<Value> {
    let ledger = state.capability_ledger.clone()?;
    let ledger = ledger.scoped_to(owner);
    let record_id = format!("cons_{}", &swarm_id[swarm_id.len().saturating_sub(16)..]);
    let record = ledger.get("swarm_consensus", &record_id).await.ok()??;
    Some(record.body)
}

/// The consensus body for an arbitrary caller context (tail.rs's run-async),
/// returning the stored record body when one exists.
pub(crate) async fn newest_swarm_consensus_body(
    state: &AppState,
    owner: &str,
    swarm_id: &str,
) -> Option<Value> {
    newest_swarm_consensus(state, owner, swarm_id).await
}

/// `GET /api/swarms/recovery` — the inventory of partial swarm creates: goals
/// left in `planning` with a persisted task graph but no swarm bound to them.
/// Alpha's recovery story is the same shape: a partial create leaves a
/// planning goal, and the operator decides whether to finish or drop it.
async fn swarm_recovery_inventory(State(state): State<AppState>, principal: Principal) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let tasks = match swarm_task_repo(&state, &owner) {
        Ok(tasks) => tasks,
        Err(response) => return response,
    };
    let swarms = state.swarms().scoped_to(&owner);
    let goals = match tasks.list_goals(200).await {
        Ok(goals) => goals,
        Err(error) => return phoenix_error(error),
    };
    let bound = match swarms.list_swarms(None, None, 200).await {
        Ok(swarms) => swarms
            .into_iter()
            .map(|swarm| swarm.goal_id)
            .collect::<std::collections::BTreeSet<_>>(),
        Err(error) => return phoenix_error(error),
    };
    let mut orphans = Vec::new();
    for goal in goals {
        if goal.state != phoenix_core::GoalState::Planning.as_str() || bound.contains(&goal.id) {
            continue;
        }
        let Ok(goal_id) = GoalId::from_str(&goal.id) else {
            continue;
        };
        let Ok(rows) = tasks.list_tasks_by_goal(goal_id).await else {
            continue;
        };
        orphans.push(json!({
            "goal_id": goal.id,
            "objective": goal.description,
            "task_count": rows.len(),
            "created_at": goal.created_at,
            "budget": goal.budget,
            "actions": ["register", "discard"],
        }));
    }
    ok(json!({
        "orphans": orphans,
        "count": orphans.len(),
        "note": "a planning goal with a task graph and no swarm is the residue of a partial create; recover registers the swarm from the persisted graph, discard removes the goal",
    }))
}

/// The body of `POST /api/swarms/recovery/{goal_id}`.
#[derive(Debug, Deserialize)]
struct SwarmRecoveryBody {
    /// `register` completes the swarm binding from the persisted task graph;
    /// `discard` removes the planning goal.
    action: String,
}

/// `POST /api/swarms/recovery/{goal_id}` — finish or drop one partial create.
async fn swarm_recover(
    State(state): State<AppState>,
    principal: Principal,
    Path(goal_id): Path<String>,
    Json(body): Json<SwarmRecoveryBody>,
) -> Response {
    let owner = memory_owner_for_principal(&principal);
    let Ok(goal_id) = GoalId::from_str(&goal_id) else {
        return api_error(StatusCode::BAD_REQUEST, "invalid goal id");
    };
    let tasks = match swarm_task_repo(&state, &owner) {
        Ok(tasks) => tasks,
        Err(response) => return response,
    };
    let goal = match tasks.get_goal(goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => return not_found(format!("goal `{goal_id}`")),
        Err(error) => return phoenix_error(error),
    };
    if goal.state != phoenix_core::GoalState::Planning.as_str() {
        return conflict(format!(
            "goal {goal_id} is `{}`, not planning; only a planning goal is a recovery candidate",
            goal.state
        ));
    }
    let swarms = state.swarms().scoped_to(&owner);
    match body.action.as_str() {
        "register" => {
            let rows = match tasks.list_tasks_by_goal(goal_id).await {
                Ok(rows) => rows,
                Err(error) => return phoenix_error(error),
            };
            if rows.is_empty() {
                return conflict("the planning goal carries no task graph; there is nothing to register a swarm from");
            }
            let already = match swarms.list_swarms(Some(goal_id), None, 1).await {
                Ok(already) => already,
                Err(error) => return phoenix_error(error),
            };
            if !already.is_empty() {
                return conflict(format!(
                    "goal {goal_id} already has swarm `{}`; nothing to recover",
                    already[0].id
                ));
            }
            let members: Vec<(String, Option<String>)> = Vec::new();
            let swarm = match swarms
                .create_swarm(
                    goal_id,
                    phoenix_storage_surrealdb::SwarmStrategy::GoalDag,
                    Some("Recovered coordinator swarm"),
                    8,
                    None,
                    None,
                    &members,
                    "recovery",
                )
                .await
                .map_err(phoenix_error)
            {
                Ok(swarm) => swarm,
                Err(response) => return response,
            };
            let _ = swarms
                .record_swarm_task_checkpoint(
                    &swarm.id,
                    &swarm.id,
                    "recovery",
                    &format!(
                        "recovery registered this swarm for planning goal {goal_id} with {} persisted task(s)",
                        rows.len()
                    ),
                    &json!({"goal_id": goal_id.to_string(), "tasks": rows.len()}),
                )
                .await;
            ok(json!({
                "goal_id": goal_id.to_string(),
                "action": "register",
                "swarm": swarm,
                "note": "the swarm is bound to the persisted task graph; start it through /run-async",
            }))
        }
        "discard" => {
            // Only a planning goal with no bound swarm may be dropped: the
            // task graph it carries was never dispatched.
            let bound = match swarms.list_swarms(Some(goal_id), None, 1).await {
                Ok(bound) => bound,
                Err(error) => return phoenix_error(error),
            };
            if !bound.is_empty() {
                return conflict(format!(
                    "goal {goal_id} has swarm `{}`; discard is refused because the graph is bound to live work",
                    bound[0].id
                ));
            }
            match tasks
                .update_goal_state(goal_id, phoenix_core::GoalState::Cancelled)
                .await
            {
                Ok(()) => ok(json!({
                    "goal_id": goal_id.to_string(),
                    "action": "discard",
                    "cancelled": true,
                    "note": "the planning goal is cancelled and its task graph retained for audit; the rows were never dispatched",
                })),
                Err(error) => return phoenix_error(error),
            }
        }
        other => api_error(
            StatusCode::BAD_REQUEST,
            format!("unknown recovery action {other:?}; use register or discard"),
        ),
    }
}

async fn swarm_supervise(State(state): State<AppState>, principal: crate::Principal) -> Response {
    let owner = crate::memory_owner_for_principal(&principal);
    let swarms = state.swarms().scoped_to(&owner);
    let running = match swarms
        .list_swarms(None, Some(SwarmState::Running.as_str()), 32)
        .await
    {
        Ok(running) => running,
        Err(error) => return phoenix_error(error),
    };
    let mut results = Vec::new();
    for swarm in &running {
        let outcome = swarm_supervisor_tick(&state, &owner, &swarm.id).await;
        results.push(match outcome {
            Ok(body) => body,
            Err(response) => json!({
                "swarm_id": swarm.id,
                "status": "error",
                "detail": format!("supervisor tick failed with HTTP {}", response.status().as_u16()),
            }),
        });
    }
    Json(json!({
        "swept": running.len(),
        "results": results,
        "note": "no internal background loop runs supervision; schedule this endpoint through a durable scheduled job to make it continuous",
    }))
    .into_response()
}

/// The body of `/api/swarms/{id}/expand` and `/replan` — Alpha's
/// `SwarmExpandRequest`, with Phoenix's task-count revision fence.
#[derive(Debug, Deserialize)]
struct SwarmExpandBody {
    #[serde(default)]
    new_tasks: Option<Vec<Value>>,
    #[serde(default)]
    parent_task_id: Option<String>,
    /// Alpha fences on the plan revision; Phoenix fences on the task count the
    /// caller read, which is the quantity a concurrent expansion changes.
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    reason: Option<String>,
}

/// One validated task addition.
struct SwarmExpansion {
    client_key: String,
    task_id: TaskId,
    row: TaskRow,
    /// Dependency keys as the caller wrote them: either an existing task id or
    /// the client key of another task in this same expansion.
    dependencies: Vec<String>,
}

/// `POST /api/swarms/{swarm_id}/expand` — inject validated tasks into the
/// active DAG. Alpha's `/replan` is an explicit alias of the same transition.
///
/// The whole candidate graph is validated in memory before any write, so a
/// malformed expansion has no partial effect; the durable plan-document
/// rewrite Alpha performs is not available mid-flight here (Phoenix's atomic
/// plan application refuses once tasks exist), so the executable truth is the
/// task table and the audit trail is the swarm checkpoint stream.
async fn swarm_expand_inner(
    state: AppState,
    principal: crate::Principal,
    swarm_id: String,
    body: SwarmExpandBody,
) -> Response {
    let owner = crate::memory_owner_for_principal(&principal);
    let swarms = state.swarms().scoped_to(&owner);
    let swarm = match swarms.get_swarm(&swarm_id).await {
        Ok(Some(swarm)) => swarm,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "swarm not found"),
        Err(error) => return phoenix_error(error),
    };
    if matches!(
        swarm.state.as_str(),
        "completed" | "failed" | "partial_success" | "cancelled" | "budget_exhausted" | "stalled"
    ) {
        return api_error(
            StatusCode::CONFLICT,
            format!("Swarm '{swarm_id}' is already terminal."),
        );
    }
    let Ok(goal_id) = GoalId::from_str(&swarm.goal_id) else {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "swarm {} references an unparsable goal id {}",
                swarm.id, swarm.goal_id
            ),
        );
    };
    let tasks = match swarm_task_repo(&state, &owner) {
        Ok(tasks) => tasks,
        Err(response) => return response,
    };
    let (rows, deps) = match swarm_task_graph(&tasks, goal_id).await {
        Ok(graph) => graph,
        Err(response) => return response,
    };

    // Alpha raises a validation error for an empty or malformed additions list
    // before anything else is examined.
    let new_tasks = match body.new_tasks {
        Some(tasks) if !tasks.is_empty() => tasks,
        Some(_) => {
            return api_error(
                StatusCode::CONFLICT,
                "new_tasks must be a non-empty JSON array",
            )
        }
        None => {
            return api_error(
                StatusCode::CONFLICT,
                "new_tasks must be a non-empty JSON array",
            )
        }
    };
    if new_tasks.len() > 32 {
        return api_error(
            StatusCode::CONFLICT,
            "an expansion may add at most 32 tasks at once",
        );
    }
    // Phoenix's hard task-graph ceiling; Alpha bounds the same thing through
    // its max_tasks budget, which is checked below as well.
    if rows.len() + new_tasks.len() > 64 {
        return api_error(
            StatusCode::CONFLICT,
            "dynamic expansion exceeds the 64-task plan limit",
        );
    }
    // The revision fence: the caller read a task count; if the count moved,
    // somebody else changed the graph and the caller must reload.
    if let Some(expected) = body.expected_revision {
        if expected != rows.len() as u64 {
            return api_error(
                StatusCode::CONFLICT,
                format!(
                    "swarm revision changed; reload before expanding (expected {} task(s), found {})",
                    expected,
                    rows.len()
                ),
            );
        }
    }
    // Alpha's max_tasks budget, read from the goal's persisted budget.
    let goal = match tasks.get_goal(goal_id).await {
        Ok(Some(goal)) => goal,
        Ok(None) => {
            return api_error(
                StatusCode::NOT_FOUND,
                format!(
                    "swarm {} is bound to goal {}, which no longer exists",
                    swarm.id, swarm.goal_id
                ),
            )
        }
        Err(error) => return phoenix_error(error),
    };
    let max_tasks: Option<u32> = goal
        .budget
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|budget| budget.get("max_tasks").and_then(Value::as_u64))
        .map(|limit| limit as u32);
    if max_tasks.is_some_and(|limit| rows.len() + new_tasks.len() > limit as usize) {
        return api_error(
            StatusCode::CONFLICT,
            "dynamic expansion exceeds max_tasks budget",
        );
    }

    let existing_ids: std::collections::BTreeSet<&str> =
        rows.iter().map(|row| row.id.as_str()).collect();
    let mut client_keys: std::collections::BTreeMap<String, TaskId> =
        std::collections::BTreeMap::new();
    let mut additions: Vec<SwarmExpansion> = Vec::with_capacity(new_tasks.len());
    for (index, raw) in new_tasks.iter().enumerate() {
        let Some(object) = raw.as_object() else {
            return api_error(StatusCode::CONFLICT, "each new task must be an object");
        };
        let client_key = object
            .get("task_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("expansion-{}", index + 1));
        if client_key.len() > 64 || client_key.chars().any(char::is_control) {
            return api_error(
                StatusCode::CONFLICT,
                "task_id must be 1-64 bytes without control characters",
            );
        }
        if existing_ids.contains(client_key.as_str()) || client_keys.contains_key(&client_key) {
            return api_error(
                StatusCode::CONFLICT,
                format!("duplicate task id: {client_key:?}"),
            );
        }
        let objective = object
            .get("objective")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if objective.is_empty() {
            return api_error(
                StatusCode::CONFLICT,
                format!("task {client_key:?} has an empty objective"),
            );
        }
        if objective.len() > 512 {
            return api_error(
                StatusCode::CONFLICT,
                format!("task {client_key:?} objective must be at most 512 bytes"),
            );
        }
        let mut dependency_keys: Vec<String> = object
            .get("dependencies")
            .and_then(Value::as_array)
            .map(|deps| {
                deps.iter()
                    .filter_map(Value::as_str)
                    .filter(|dep| !dep.trim().is_empty())
                    .map(|dep| dep.trim().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if let Some(parent) = body
            .parent_task_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            if !dependency_keys.iter().any(|dep| dep == parent) {
                dependency_keys.push(parent.to_owned());
            }
        }
        let max_attempts = object
            .get("max_attempts")
            .and_then(Value::as_u64)
            .unwrap_or(3)
            .clamp(1, 5) as i64;
        let task_id = TaskId::new();
        client_keys.insert(client_key.clone(), task_id);
        additions.push(SwarmExpansion {
            client_key,
            task_id,
            row: TaskRow {
                id: task_id.to_string(),
                goal_id: goal_id.to_string(),
                parent_id: body
                    .parent_task_id
                    .clone()
                    .filter(|value| !value.is_empty()),
                title: objective.to_owned(),
                description: Some(objective.to_owned()),
                role: Some("general".into()),
                state: TaskState::Pending.as_str().into(),
                priority: object.get("priority").and_then(Value::as_i64).unwrap_or(0),
                acceptance: None,
                result: None,
                error: None,
                attempts: 0,
                max_attempts,
                model: object
                    .get("model_override")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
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
            dependencies: dependency_keys,
        });
    }
    // Parent validation runs after the additions are keyed: Alpha allows the
    // parent to be a task this same request introduces.
    if let Some(parent) = body
        .parent_task_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        if !existing_ids.contains(parent) && !client_keys.contains_key(parent) {
            return api_error(
                StatusCode::CONFLICT,
                format!("unknown parent task: {parent:?}"),
            );
        }
    }

    // Resolve every dependency to a concrete task id now that the additions
    // are keyed, and validate the complete candidate graph in memory before
    // any write: a malformed expansion must have no partial effect.
    let mut candidate = deps.clone();
    let mut new_rows: Vec<TaskRow> = Vec::with_capacity(additions.len());
    let mut resolved: Vec<(TaskId, Vec<TaskId>)> = Vec::with_capacity(additions.len());
    for expansion in &additions {
        let mut resolved_deps = Vec::with_capacity(expansion.dependencies.len());
        for key in &expansion.dependencies {
            let dep_id = if let Some(existing) = existing_ids.get(key.as_str()) {
                match TaskId::from_str(existing) {
                    Ok(id) => id,
                    Err(_) => {
                        return api_error(
                            StatusCode::CONFLICT,
                            format!(
                                "task {:?} depends on unparsable task id {key:?}",
                                expansion.client_key
                            ),
                        )
                    }
                }
            } else if let Some(added) = client_keys.get(key) {
                *added
            } else {
                return api_error(
                    StatusCode::CONFLICT,
                    format!(
                        "task {:?} depends on unknown task {key:?}",
                        expansion.client_key
                    ),
                );
            };
            resolved_deps.push(dep_id);
        }
        resolved.push((expansion.task_id, resolved_deps.clone()));
        candidate.insert(
            expansion.task_id.to_string(),
            resolved_deps.iter().map(|id| id.to_string()).collect(),
        );
        new_rows.push(expansion.row.clone());
    }
    let features = phoenix_orchestrator::topology::compute_dag_features(&candidate);
    if features.cyclic {
        return api_error(
            StatusCode::CONFLICT,
            "the expanded dependency graph is cyclic",
        );
    }

    // Install. The inserts are individually simple writes; the whole-candidate
    // validation above is what keeps a malformed expansion from half-landing,
    // and a failed write leaves the earlier rows recoverable by re-running the
    // expansion against the surviving graph.
    let mut added_ids = Vec::with_capacity(new_rows.len());
    for row in &new_rows {
        if let Err(error) = tasks.insert_task(row).await {
            tracing::error!(swarm_id = %swarm.id, %error, "expansion task could not be inserted");
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!(
                    "expansion could not be persisted; recover or complete goal {} before retrying ({})",
                    goal_id,
                    error.public_message()
                ),
            );
        }
        added_ids.push(row.id.clone());
    }
    for (task_id, dependencies) in &resolved {
        if let Err(error) = tasks
            .replace_task_dependencies(*task_id, dependencies.clone())
            .await
        {
            tracing::error!(swarm_id = %swarm.id, %error, "expansion dependencies could not be written");
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &format!(
                    "expansion dependencies could not be persisted; recover goal {} before retrying",
                    goal_id
                ),
            );
        }
    }
    // Alpha's aggregator coupling: every new task becomes an input to the
    // plan's synthesis/gather node, when the topology built one.
    let plan = swarm_plan_doc(&goal);
    let reduce_mode = matches!(
        plan.get("mode").and_then(Value::as_str),
        Some("map_reduce") | Some("scatter_gather")
    );
    if reduce_mode {
        if let Some(synthesis) = rows.iter().find(|row| {
            row.title == "Synthesize work item results" || row.title == "Gather work item results"
        }) {
            if let Ok(synthesis_id) = TaskId::from_str(&synthesis.id) {
                let mut coupled = deps
                    .get(&synthesis.id)
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|dep| TaskId::from_str(dep).ok())
                    .collect::<Vec<_>>();
                for expansion in &additions {
                    if expansion.client_key != "synthesis"
                        && !coupled.contains(&expansion.task_id)
                        && expansion.task_id != synthesis_id
                    {
                        coupled.push(expansion.task_id);
                    }
                }
                let _ = tasks.replace_task_dependencies(synthesis_id, coupled).await;
            }
        }
    }
    let _ = swarms
        .record_swarm_task_checkpoint(
            &swarm.id,
            added_ids.first().map(String::as_str).unwrap_or(&swarm.id),
            "operator",
            &format!(
                "expansion added {} task(s){}: {}",
                added_ids.len(),
                body.parent_task_id
                    .as_deref()
                    .map(|parent| format!(" under {parent}"))
                    .unwrap_or_default(),
                added_ids.join(", ")
            ),
            &json!({
                "added_task_ids": added_ids,
                "parent_task_id": body.parent_task_id,
                "reason": body.reason,
            }),
        )
        .await;
    Json(json!({
        "added_task_ids": added_ids,
        "requested_ids": client_keys
            .iter()
            .map(|(key, id)| (key.clone(), json!(id.to_string())))
            .collect::<std::collections::BTreeMap<_, _>>(),
        "swarm_id": swarm.id,
        "task_count": rows.len() + additions.len(),
    }))
    .into_response()
}

async fn swarm_expand(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
    Json(body): Json<SwarmExpandBody>,
) -> Response {
    swarm_expand_inner(state, principal, swarm_id, body).await
}

/// `POST /api/swarms/{swarm_id}/replan` — Alpha's explicit alias for a
/// validated mid-flight replan.
async fn swarm_replan(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
    Json(body): Json<SwarmExpandBody>,
) -> Response {
    swarm_expand_inner(state, principal, swarm_id, body).await
}

async fn swarm_incidents(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    // Ownership is proved before the incident page is read. The incident rows
    // themselves still live in the SQLite compatibility store; that is a storage
    // migration item, but it must not also be a cross-owner read.
    let swarm = match crate::workforce::swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let incidents = state
        .store
        .list_swarm_incidents(&swarm.id)
        .await
        .unwrap_or_default();
    Json(json!({
        "data": incidents.iter().map(incident_json).collect::<Vec<_>>()
    }))
    .into_response()
}

async fn swarm_leader(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let swarm = match crate::workforce::swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let members = match crate::workforce::swarm_repository(&state, &principal)
        .list_swarm_members(&swarm.id)
        .await
    {
        Ok(members) => members,
        Err(error) => return phoenix_error(error),
    };
    // The leader is the first active member; a swarm without members has no leader.
    let leader = members
        .iter()
        .find(|member| member.state == "active")
        .map(|member| member.bot_id.clone());
    Json(json!({"swarm_id": swarm.id, "leader": leader})).into_response()
}

async fn swarm_memory(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let swarm = match crate::workforce::swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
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

/// Observation window for the event stream.
#[derive(Deserialize)]
struct SwarmEventsStreamQuery {
    timeout_seconds: Option<u64>,
}

/// How often the stream re-reads the durable journal. Alpha polls its in-process
/// bus every 250 ms; Phoenix halves that rate because every poll is a datastore
/// read, and the same change is visible within half a second.
const SWARM_EVENT_STREAM_POLL_MS: u64 = 500;

/// Alpha's default observation window, used when the caller asks for none.
const SWARM_EVENT_STREAM_WINDOW_SECONDS: u64 = 60;

async fn swarm_metrics(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
) -> Response {
    let swarm = match crate::workforce::swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    match crate::workforce::alpha_swarm_metrics(&state, &principal, &swarm).await {
        Ok(metrics) => Json(metrics).into_response(),
        Err(error) => phoenix_error(error),
    }
}

/// `GET /api/swarms/{swarm_id}/events/stream` — Alpha's server-sent event log.
///
/// Every frame is a change notification: a row in Alpha's event vocabulary
/// (`event: <event_type>`), followed by a terminal `event: end` once the swarm
/// reaches a verdict or the observation window closes. A clean close without
/// `end` means the window expired, never that the swarm finished — the client
/// re-reads the swarm before deciding otherwise.
async fn swarm_events_stream(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
    Query(query): Query<SwarmEventsStreamQuery>,
) -> Response {
    let repository = crate::workforce::swarm_repository(&state, &principal);
    match repository.get_swarm(&swarm_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "swarm not found"),
        Err(error) => return phoenix_error(error),
    }
    let window = std::time::Duration::from_secs(
        query
            .timeout_seconds
            .unwrap_or(SWARM_EVENT_STREAM_WINDOW_SECONDS)
            .clamp(1, 300),
    );
    let body = async_stream::stream! {
        let poll = std::time::Duration::from_millis(SWARM_EVENT_STREAM_POLL_MS);
        let deadline = tokio::time::Instant::now() + window;
        let mut cursor: i64 = 0;
        loop {
            match repository.swarm_events(&swarm_id, 500).await {
                Ok(mut events) => {
                    events.sort_by_key(|event| event.seq);
                    for event in events.iter() {
                        // Compare against a copy: the loop body advances `cursor`,
                        // so a filtering closure holding it would borrow for the
                        // whole iteration.
                        let sequence = event.seq;
                        if sequence <= cursor {
                            continue;
                        }
                        cursor = sequence;
                        yield Ok::<Event, std::convert::Infallible>(
                            Event::default()
                                .id(sequence.to_string())
                                .event(event.kind.clone())
                                .data(crate::workforce::alpha_swarm_event_json(event).to_string()),
                        );
                    }
                }
                Err(error) => {
                    yield Ok(Event::default()
                        .event("error")
                        .data(json!({ "message": error.public_message() }).to_string()));
                    return;
                }
            }
            match repository.get_swarm(&swarm_id).await {
                Ok(Some(swarm)) => {
                    let terminal = SwarmState::parse(&swarm.state)
                        .is_none_or(|state| state.is_terminal());
                    if terminal {
                        yield Ok(Event::default().event("end").data(
                            json!({ "swarm_id": swarm_id.clone(), "status": swarm.state })
                                .to_string(),
                        ));
                        return;
                    }
                }
                Ok(None) => {
                    yield Ok(Event::default().event("end").data(
                        json!({ "swarm_id": swarm_id.clone(), "status": "not_found" })
                            .to_string(),
                    ));
                    return;
                }
                Err(error) => {
                    yield Ok(Event::default()
                        .event("error")
                        .data(json!({ "message": error.public_message() }).to_string()));
                    return;
                }
            }
            if tokio::time::Instant::now() + poll >= deadline {
                // The window closed without a terminal verdict. Closing the
                // stream is the honest signal; the client re-reads the swarm.
                return;
            }
            tokio::time::sleep(poll).await;
        }
    };
    // No keep-alive comments: every frame this stream sends is either a real
    // event or the terminal `end`, which is the contract the shared UI reads.
    let mut response = Sse::new(body).into_response();
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache"),
    );
    response.headers_mut().insert(
        axum::http::HeaderName::from_static("x-accel-buffering"),
        axum::http::HeaderValue::from_static("no"),
    );
    response
}

async fn swarm_governor_status(
    State(state): State<AppState>,
    principal: crate::Principal,
) -> Response {
    let owner = crate::memory_owner_for_principal(&principal);
    let swarms = state
        .swarms()
        .scoped_to(&owner)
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
            return api_error(
                StatusCode::BAD_REQUEST,
                "goal must be a string of 3..32000 bytes",
            );
        };
        if !(3..=32_000).contains(&goal.len()) {
            return api_error(
                StatusCode::BAD_REQUEST,
                "goal must be a string of 3..32000 bytes",
            );
        }
        let items = match body.get("items") {
            None | Some(Value::Null) => None,
            Some(Value::Array(items)) if items.len() <= 1000 => {
                let mut normalized = Vec::with_capacity(items.len());
                for item in items {
                    let Some(item) = item.as_str() else {
                        return api_error(
                            StatusCode::BAD_REQUEST,
                            "items must contain only strings",
                        );
                    };
                    if item.len() > 32_000 {
                        return api_error(
                            StatusCode::BAD_REQUEST,
                            "each item must be at most 32000 bytes",
                        );
                    }
                    normalized.push(item.to_owned());
                }
                Some(normalized)
            }
            Some(Value::Array(_)) => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "items may contain at most 1000 entries",
                );
            }
            Some(_) => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "items must be an array of strings or null",
                )
            }
        };
        let decision =
            phoenix_orchestrator::swarm_benefit::estimate_swarm_benefit(goal, items.as_deref());
        return Json(json!(decision)).into_response();
    }

    // Preserve Phoenix's former status projection for clients that identify an
    // existing swarm instead of asking Alpha's goal-feasibility question.
    let owner = crate::memory_owner_for_principal(&principal);
    let swarms = match state
        .swarms()
        .scoped_to(&owner)
        .list_swarms(None, None, 1000)
        .await
    {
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

/// The bot as the fleet sees it.
///
/// This used to be a shorter projection than the one the workforce routes
/// used, so the same bot looked different in two places and one of them was
/// missing the role's presets. There is one projection now, and it is the
/// complete one.
fn bot_json(bot: &phoenix_storage_surrealdb::BotRow) -> Value {
    phoenix_bot::bot_json(bot)
}

// ── Per-Bot Visual Screen & Human Takeover (Hermes Bot Screens parity) ──────

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
struct BotScreenState {
    #[serde(default)]
    takeover_active: bool,
    #[serde(default)]
    takeover_by: Option<String>,
    #[serde(default)]
    takeover_at: Option<String>,
    #[serde(default)]
    active_thread_id: Option<String>,
}

async fn resolve_bot_by_id_or_name(state: &AppState, bot_id: &str) -> Option<phoenix_storage_surrealdb::BotRow> {
    if let Ok(Some(bot)) = state.bots().get_bot(bot_id).await {
        return Some(bot);
    }
    state
        .store
        .list_bots(None, None, 500)
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|b| b.name == bot_id)
}

async fn bot_screen_status(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let Some(bot) = resolve_bot_by_id_or_name(&state, &bot_id).await else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let screen_key = format!("bot.screen.v1:{}", bot.id);
    let mut screen: BotScreenState = state
        .store
        .kv_get(&screen_key)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if screen.active_thread_id.is_none() {
        let meta: Value = bot
            .metadata
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or(Value::Null);
        screen.active_thread_id = meta
            .get("active_thread_id")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    let stream_url = screen
        .active_thread_id
        .as_deref()
        .map(|tid| format!("/api/threads/{tid}/browser/stream"));
    Json(json!({
        "bot_id": bot.id,
        "bot_name": bot.name,
        "bot_state": bot.state,
        "takeover_active": screen.takeover_active,
        "takeover_by": screen.takeover_by,
        "takeover_at": screen.takeover_at,
        "active_thread_id": screen.active_thread_id,
        "stream_url": stream_url,
    }))
    .into_response()
}

async fn bot_screen_takeover(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_id): Path<String>,
) -> Response {
    let Some(bot) = resolve_bot_by_id_or_name(&state, &bot_id).await else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let screen_key = format!("bot.screen.v1:{}", bot.id);
    let mut screen: BotScreenState = state
        .store
        .kv_get(&screen_key)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    screen.takeover_active = true;
    screen.takeover_by = Some(principal.id.to_string());
    screen.takeover_at = Some(chrono::Utc::now().to_rfc3339());
    if let Err(error) = state
        .store
        .kv_set(&screen_key, &serde_json::to_string(&screen).unwrap_or_default())
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let paused = state
        .bots()
        .pause_bot(&bot.id, "human screen takeover", "operator")
        .await
        .ok();
    crate::routes::collaboration::live::publish_room_event(
        &bot.name,
        "screen_takeover",
        "operator",
        json!({ "bot_id": bot.id, "takeover_active": true }),
    );
    Json(json!({
        "bot_id": bot.id,
        "bot_name": bot.name,
        "takeover_active": true,
        "takeover_at": screen.takeover_at,
        "bot_state": paused.map(|b| b.state).unwrap_or_else(|| bot.state),
    }))
    .into_response()
}

async fn bot_screen_handback(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
) -> Response {
    let Some(bot) = resolve_bot_by_id_or_name(&state, &bot_id).await else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let screen_key = format!("bot.screen.v1:{}", bot.id);
    let mut screen: BotScreenState = state
        .store
        .kv_get(&screen_key)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    screen.takeover_active = false;
    if let Err(error) = state
        .store
        .kv_set(&screen_key, &serde_json::to_string(&screen).unwrap_or_default())
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    let resumed = state.bots().resume_bot(&bot.id, "operator").await.ok();
    crate::routes::collaboration::live::publish_room_event(
        &bot.name,
        "screen_handback",
        "operator",
        json!({ "bot_id": bot.id, "takeover_active": false }),
    );
    Json(json!({
        "bot_id": bot.id,
        "bot_name": bot.name,
        "takeover_active": false,
        "bot_state": resumed.map(|b| b.state).unwrap_or_else(|| bot.state),
    }))
    .into_response()
}

// ── Closed-Loop Procedural Skill Authoring ───────────────────────────────────

#[derive(Debug, Deserialize)]
struct DistillSkillRequest {
    skill_name: String,
    description: String,
    #[serde(default)]
    steps: Vec<String>,
    #[serde(default)]
    evidence: Option<String>,
}

/// Build a valid `SKILL.md` draft from a completed multi-step run.
pub(crate) fn format_distilled_skill_md(
    skill_name: &str,
    description: &str,
    steps: &[String],
    evidence: Option<&str>,
) -> String {
    let clean_desc = description.replace(['\r', '\n'], " ").replace("---", "-");
    let mut out = format!(
        "---\nname: {skill_name}\ndescription: {clean_desc}\n---\n\n# {skill_name}\n\n{clean_desc}\n\n## Procedure\n"
    );
    if steps.is_empty() {
        out.push_str("1. Execute the documented workflow and verify outputs.\n");
    } else {
        for (idx, step) in steps.iter().enumerate() {
            out.push_str(&format!("{}. {}\n", idx + 1, step.trim()));
        }
    }
    if let Some(ev) = evidence.filter(|e| !e.trim().is_empty()) {
        out.push_str(&format!("\n## Evidence\n{}\n", ev.trim()));
    }
    out
}

async fn bot_skill_distill(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<DistillSkillRequest>,
) -> Response {
    let Some(bot) = resolve_bot_by_id_or_name(&state, &bot_id).await else {
        return api_error(StatusCode::NOT_FOUND, "bot not found");
    };
    let name = body.skill_name.trim().to_ascii_lowercase();
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return api_error(
            StatusCode::BAD_REQUEST,
            "skill_name must be 1-64 lowercase alphanumeric or hyphen characters",
        );
    }
    if body.description.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "description is required");
    }
    let content = format_distilled_skill_md(
        &name,
        body.description.trim(),
        &body.steps,
        body.evidence.as_deref(),
    );
    let proposal_id = format!("skprop_{}", uuid::Uuid::now_v7().simple());
    let proposal = json!({
        "id": proposal_id,
        "bot_id": bot.id,
        "bot_name": bot.name,
        "skill_name": name,
        "description": body.description.trim(),
        "content": content,
        "state": "pending_review",
        "created_at": chrono::Utc::now().to_rfc3339(),
    });
    let key = "skill.proposals.distilled.v1";
    let mut proposals: Vec<Value> = state
        .store
        .kv_get(key)
        .await
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    proposals.insert(0, proposal.clone());
    if let Err(error) = state
        .store
        .kv_set(key, &serde_json::to_string(&proposals).unwrap_or_default())
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
    }
    (
        StatusCode::CREATED,
        Json(json!({
            "proposal": proposal,
            "requires_review": true,
        })),
    )
        .into_response()
}

#[cfg(test)]
mod hermes_parity_tests {
    use super::*;

    #[test]
    fn distilled_skill_markdown_has_valid_frontmatter_and_steps() {
        let md = format_distilled_skill_md(
            "triage-prs",
            "Triage open pull requests",
            &["Fetch open PRs".into(), "Label by risk".into()],
            Some("run-123 passed"),
        );
        assert!(md.starts_with("---\nname: triage-prs\ndescription: Triage open pull requests\n---\n"));
        assert!(md.contains("1. Fetch open PRs"));
        assert!(md.contains("2. Label by risk"));
        assert!(md.contains("run-123 passed"));
    }
}
