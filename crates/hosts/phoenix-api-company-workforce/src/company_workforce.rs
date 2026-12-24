use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use phoenix_core::{GoalId, GoalState, SwarmState, TaskId, TaskState, ThreadId};
use phoenix_skills::workspace::{AuthoredSkill, BotSkillWorkspace};
use phoenix_storage_surrealdb::TaskRepository;
use phoenix_storage_surrealdb::{
    BotModelConfigRow, BotRoutineRow, BotRow, GoalRow, ManagedSubagentRow, MessageRow,
    SwarmIncidentRow, TaskRow, WorkforceEventRow,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::str::FromStr;
use std::sync::Arc;

use crate::routes::parity::{conflict, map_error, not_found, ok};
use crate::{api_error, memory_owner_for_principal, phoenix_error, AppState};
use phoenix_security::identity::Principal;

pub fn router() -> Router<AppState> {
    Router::new()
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
            get(get_bot_routine)
                .patch(update_bot_routine)
                .delete(delete_bot_routine),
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
        .route("/api/bots/{bot_id}/skills", get(bot_skills))
        .route("/api/bots/{bot_id}/skills/distill", post(bot_skill_distill))
        .route(
            "/api/bots/{bot_id}/skills/authored/{skill_name}/enable",
            post(enable_authored_skill),
        )
        .route(
            "/api/bots/{bot_id}/skills/authored/{skill_name}/disable",
            post(disable_authored_skill),
        )
        .route(
            "/api/bots/{bot_id}/skills/authored/{skill_name}",
            delete(remove_authored_skill),
        )
        .route(
            "/api/bots/{bot_id}/skills/pending/{proposal_id}/approve",
            post(approve_authored_skill),
        )
        .route(
            "/api/bots/{bot_id}/skills/pending/{proposal_id}/reject",
            post(reject_authored_skill),
        )
        .route("/api/bots/departments", get(bot_departments))
        .route("/api/bots/events", get(bot_events))
        .route("/api/bots/health/overview", get(bot_health_overview))
        .route(
            "/api/bots/{bot_id}/routines/due",
            get(bot_routines_due),
        )
        .route(
            "/api/bots/{bot_id}/routines/{routine_name}/run",
            post(run_bot_routine),
        )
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
        .route("/api/subagents", get(list_subagents).post(create_subagent))
        .route(
            "/api/subagents/{name}",
            get(get_subagent).put(update_subagent),
        )
        // The managed-subagent store has no delete operation, so the old
        // DELETE (which only cancelled) is an explicit cancel: the row stays,
        // its state says cancelled, and the route no longer claims a removal
        // that never happened.
        .route(
            "/api/subagents/{name}/cancel",
            post(cancel_managed_subagent),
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
            get(subagent_result).post(record_subagent_result),
        )
}

/// One bot lookup answered honestly: only `Ok(None)` is a 404.
///
/// A failed read is not evidence that the bot is absent. It keeps its own
/// message and is answered as a server failure, so an operator never sees
/// "bot not found" for a store that was simply unreachable.
fn bot_lookup_answer(
    handle: &str,
    lookup: phoenix_core::Result<Option<BotRow>>,
) -> Result<BotRow, Response> {
    match lookup {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err(api_error(
            StatusCode::NOT_FOUND,
            format!("bot `{handle}` not found"),
        )),
        Err(error) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            error.public_message(),
        )),
    }
}

/// Resolve one bot handle (id first, then name) for a route.
///
/// The single resolver for the bot routes in this file: every caller gets the
/// same rule - a storage error is a 500, never a 404.
async fn bot_or_error(state: &AppState, bot_id: &str) -> Result<BotRow, Response> {
    match state.bots().get_bot(bot_id).await {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => bot_lookup_answer(bot_id, state.bots().get_bot_by_name(bot_id).await),
        Err(error) => bot_lookup_answer(bot_id, Err(error)),
    }
}

async fn bot_companies(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    principal: crate::Principal,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let handle = bot.name.trim().to_ascii_lowercase();
    let owner = crate::memory_owner_for_principal(&principal);
    // A failed company read is NOT "no employment": answer with the store's
    // own refusal instead of an empty list the UI would read as "unemployed".
    let docs = match super::companies::list_company_docs(&state, &owner, 500).await {
        Ok(docs) => docs,
        Err((status, detail)) => return crate::api_error(status, &detail),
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

async fn bot_projects(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    principal: crate::Principal,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let handle = bot.name.trim().to_ascii_lowercase();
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
            return crate::api_error(StatusCode::SERVICE_UNAVAILABLE, error.public_message())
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

#[derive(Debug, Deserialize)]
pub struct Capabilities {
    pub capabilities: Vec<String>,
    /// Absent means "leave the stored toolsets alone": only a field the
    /// request actually declares may be patched.
    #[serde(default)]
    pub toolsets: Option<Vec<String>>,
    /// Same contract as `toolsets`.
    #[serde(default)]
    pub skills: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotSubagentPresetSelection {
    pub preset_id: Value,
}

#[derive(Debug, Deserialize)]
pub struct ModelConfig {
    pub model: String,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct CreateRoutine {
    pub name: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub trigger: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub struct CreateSubagent {
    pub name: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub objective: Option<String>,
    #[serde(default)]
    pub bot_name: Option<String>,
    #[serde(default)]
    pub parent_run_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSubagent {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub bot_name: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

async fn bot_capabilities(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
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
    if let Err(response) = bot_or_error(&state, &bot_id).await {
        return response;
    }
    let patch = phoenix_core::BotPatch {
        capabilities: Some(body.capabilities),
        toolsets: body.toolsets,
        skills: body.skills,
        ..Default::default()
    };
    match state
        .bot_service()
        .patch_bot(&bot_id, patch, "operator")
        .await
    {
        // Report the stored profile, not the request: a field the request did
        // not declare keeps its previous value and must not be echoed as [].
        Ok(updated) => Json(json!({
            "bot_id": updated.id,
            "capabilities": updated.capabilities,
            "toolsets": updated.toolsets,
            "skills": updated.skills,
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
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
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
                    format!("bot metadata is invalid JSON: {error}"),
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
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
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
                    format!("bot metadata is invalid JSON: {error}"),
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

/// Top-level keys the per-bot model block may carry. Anything else is not
/// consumed by the resolver, so it is rejected instead of silently stored.
const MODEL_CONFIG_KEYS: &[&str] = &["primary", "fallbacks", "sampling", "counsel", "mixture"];
const COUNSEL_KEYS: &[&str] = &["enabled", "members", "rounds", "quorum", "effort"];
const MIXTURE_KEYS: &[&str] = &[
    "enabled",
    "references",
    "aggregator",
    "strategy",
    "max_workers",
];
const MAX_FALLBACKS: usize = 5;
const MAX_MIXTURE_REFERENCES: usize = 5;
const MAX_COUNSEL_MEMBERS: usize = 5;
const MAX_COUNSEL_ROUNDS: u64 = 5;
const MAX_MIXTURE_WORKERS: u64 = 8;
const MIXTURE_STRATEGIES: &[&str] = &["parallel", "sequential"];

fn config_issue(code: &str, field: &str, message: String) -> Value {
    json!({
        "code": code,
        "field": field,
        "message": message,
        "severity": "error",
    })
}

fn known_models_text(known_models: &[String]) -> String {
    if known_models.is_empty() {
        "this install declares no models".to_string()
    } else {
        format!("known models: {}", known_models.join(", "))
    }
}

/// A model reference is usable when it names a configured model. `inherit`
/// means "fall through to the next precedence level" and is always allowed.
fn model_reference_issues(
    field: &str,
    reference: &str,
    known_models: &[String],
    issues: &mut Vec<Value>,
) {
    let reference = reference.trim();
    if reference.is_empty() {
        issues.push(config_issue(
            "empty_model",
            field,
            "model references must not be empty".into(),
        ));
        return;
    }
    if reference != "inherit" && !known_models.iter().any(|model| model == reference) {
        issues.push(config_issue(
            "unknown_model",
            field,
            format!(
                "`{reference}` is not a configured model ({})",
                known_models_text(known_models)
            ),
        ));
    }
}

/// Sampling parameters are provider knobs, never a place for credentials.
/// Keys are matched by whole segment (`api_key`, `hf-token`, `apiKey`) so a
/// legitimate parameter such as `max_tokens` is not mistaken for a token.
fn credential_shaped_config_key(key: &str) -> bool {
    const EXACT_SEGMENTS: &[&str] = &[
        "key",
        "auth",
        "token",
        "secret",
        "password",
        "passwd",
        "apikey",
        "authorization",
        "bearer",
        "credential",
    ];
    const COMPACT_MARKERS: &[&str] = &[
        "apikey",
        "authtoken",
        "accesstoken",
        "refreshtoken",
        "secretkey",
        "privatekey",
        "accesskey",
        "authorization",
        "bearer",
        "password",
    ];
    let normalized = key.trim().to_ascii_lowercase();
    let compact: String = normalized
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    normalized
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|segment| !segment.is_empty())
        .any(|segment| EXACT_SEGMENTS.contains(&segment))
        || COMPACT_MARKERS
            .iter()
            .any(|marker| compact.contains(marker))
}

fn sampling_issues(sampling: &Value, issues: &mut Vec<Value>) {
    let Some(object) = sampling.as_object() else {
        issues.push(config_issue(
            "invalid_type",
            "sampling",
            "sampling must be an object of scalar parameters".into(),
        ));
        return;
    };
    for (key, value) in object {
        if credential_shaped_config_key(key) {
            issues.push(config_issue(
                "credential_shaped_key",
                &format!("sampling.{key}"),
                format!(
                    "`{key}` looks like a credential. Sampling parameters must never carry secrets; credentials belong in provider configuration."
                ),
            ));
            continue;
        }
        if !value.is_string() && !value.is_number() && !value.is_boolean() && !value.is_null() {
            issues.push(config_issue(
                "invalid_sampling_value",
                &format!("sampling.{key}"),
                format!("`{key}` must be a string, number, boolean or null"),
            ));
        }
    }
}

fn counsel_issues(counsel: &Value, known_models: &[String], issues: &mut Vec<Value>) {
    let Some(object) = counsel.as_object() else {
        issues.push(config_issue(
            "invalid_type",
            "counsel",
            "counsel must be an object".into(),
        ));
        return;
    };
    for key in object.keys() {
        if !COUNSEL_KEYS.contains(&key.as_str()) {
            issues.push(config_issue(
                "unknown_field",
                &format!("counsel.{key}"),
                format!(
                    "`{key}` is not a counsel field (allowed: {})",
                    COUNSEL_KEYS.join(", ")
                ),
            ));
        }
    }
    if let Some(enabled) = object.get("enabled") {
        if !enabled.is_boolean() && !enabled.is_null() {
            issues.push(config_issue(
                "invalid_type",
                "counsel.enabled",
                "counsel.enabled must be a boolean".into(),
            ));
        }
    }
    let mut member_count = 0;
    match object.get("members") {
        None | Some(Value::Null) => {}
        Some(Value::Array(members)) => {
            member_count = members.len();
            if members.len() > MAX_COUNSEL_MEMBERS {
                issues.push(config_issue(
                    "too_many_counsel_members",
                    "counsel.members",
                    format!(
                        "at most {MAX_COUNSEL_MEMBERS} counsel members are supported; got {}",
                        members.len()
                    ),
                ));
            }
            for (index, member) in members.iter().enumerate() {
                match member {
                    Value::String(reference) => model_reference_issues(
                        &format!("counsel.members[{index}]"),
                        reference,
                        known_models,
                        issues,
                    ),
                    _ => issues.push(config_issue(
                        "invalid_type",
                        &format!("counsel.members[{index}]"),
                        "each counsel member must be a model name string".into(),
                    )),
                }
            }
        }
        Some(_) => issues.push(config_issue(
            "invalid_type",
            "counsel.members",
            "counsel.members must be an array of model names".into(),
        )),
    }
    match object.get("rounds") {
        None | Some(Value::Null) => {}
        Some(Value::Number(number)) => match number.as_u64() {
            Some(rounds) if (1..=MAX_COUNSEL_ROUNDS).contains(&rounds) => {}
            Some(rounds) => issues.push(config_issue(
                "invalid_counsel_rounds",
                "counsel.rounds",
                format!("counsel.rounds must be between 1 and {MAX_COUNSEL_ROUNDS}; got {rounds}"),
            )),
            None => issues.push(config_issue(
                "invalid_counsel_rounds",
                "counsel.rounds",
                "counsel.rounds must be a positive integer".into(),
            )),
        },
        Some(_) => issues.push(config_issue(
            "invalid_type",
            "counsel.rounds",
            "counsel.rounds must be a positive integer".into(),
        )),
    }
    match object.get("quorum") {
        None | Some(Value::Null) => {}
        Some(Value::Number(number)) => match number.as_u64() {
            Some(quorum)
                if quorum <= MAX_COUNSEL_MEMBERS as u64
                    && (member_count == 0 || quorum <= member_count as u64) => {}
            Some(quorum) => issues.push(config_issue(
                "invalid_counsel_quorum",
                "counsel.quorum",
                format!(
                    "counsel.quorum must not exceed the member count; got {quorum} for {member_count} members"
                ),
            )),
            None => issues.push(config_issue(
                "invalid_counsel_quorum",
                "counsel.quorum",
                "counsel.quorum must be a non-negative integer".into(),
            )),
        },
        Some(_) => issues.push(config_issue(
            "invalid_type",
            "counsel.quorum",
            "counsel.quorum must be a non-negative integer".into(),
        )),
    }
    if let Some(effort) = object.get("effort") {
        if !effort.is_string() && !effort.is_null() {
            issues.push(config_issue(
                "invalid_type",
                "counsel.effort",
                "counsel.effort must be a string or null".into(),
            ));
        }
    }
}

fn mixture_issues(mixture: &Value, known_models: &[String], issues: &mut Vec<Value>) {
    let Some(object) = mixture.as_object() else {
        issues.push(config_issue(
            "invalid_type",
            "mixture",
            "mixture must be an object".into(),
        ));
        return;
    };
    for key in object.keys() {
        if !MIXTURE_KEYS.contains(&key.as_str()) {
            issues.push(config_issue(
                "unknown_field",
                &format!("mixture.{key}"),
                format!(
                    "`{key}` is not a mixture field (allowed: {})",
                    MIXTURE_KEYS.join(", ")
                ),
            ));
        }
    }
    if let Some(enabled) = object.get("enabled") {
        if !enabled.is_boolean() && !enabled.is_null() {
            issues.push(config_issue(
                "invalid_type",
                "mixture.enabled",
                "mixture.enabled must be a boolean".into(),
            ));
        }
    }
    match object.get("references") {
        None | Some(Value::Null) => {}
        Some(Value::Array(references)) => {
            if references.len() > MAX_MIXTURE_REFERENCES {
                issues.push(config_issue(
                    "too_many_mixture_references",
                    "mixture.references",
                    format!(
                        "at most {MAX_MIXTURE_REFERENCES} mixture references are supported; got {}",
                        references.len()
                    ),
                ));
            }
            for (index, reference) in references.iter().enumerate() {
                match reference {
                    Value::String(reference) => model_reference_issues(
                        &format!("mixture.references[{index}]"),
                        reference,
                        known_models,
                        issues,
                    ),
                    _ => issues.push(config_issue(
                        "invalid_type",
                        &format!("mixture.references[{index}]"),
                        "each mixture reference must be a model name string".into(),
                    )),
                }
            }
        }
        Some(_) => issues.push(config_issue(
            "invalid_type",
            "mixture.references",
            "mixture.references must be an array of model names".into(),
        )),
    }
    match object.get("aggregator") {
        None | Some(Value::Null) => {}
        Some(Value::String(aggregator)) => {
            if !aggregator.trim().is_empty() {
                model_reference_issues("mixture.aggregator", aggregator, known_models, issues);
            }
        }
        Some(_) => issues.push(config_issue(
            "invalid_type",
            "mixture.aggregator",
            "mixture.aggregator must be a model name string or null".into(),
        )),
    }
    if let Some(strategy) = object.get("strategy") {
        match strategy.as_str() {
            Some(strategy) if MIXTURE_STRATEGIES.contains(&strategy) => {}
            _ => issues.push(config_issue(
                "invalid_mixture_strategy",
                "mixture.strategy",
                format!(
                    "mixture.strategy must be one of {}",
                    MIXTURE_STRATEGIES.join(", ")
                ),
            )),
        }
    }
    match object.get("max_workers") {
        None | Some(Value::Null) => {}
        Some(Value::Number(number)) => match number.as_u64() {
            Some(workers) if (1..=MAX_MIXTURE_WORKERS).contains(&workers) => {}
            _ => issues.push(config_issue(
                "invalid_mixture_workers",
                "mixture.max_workers",
                format!(
                    "mixture.max_workers must be an integer between 1 and {MAX_MIXTURE_WORKERS}"
                ),
            )),
        },
        Some(_) => issues.push(config_issue(
            "invalid_type",
            "mixture.max_workers",
            "mixture.max_workers must be an integer".into(),
        )),
    }
}

/// Validate one per-bot model block against the configured model list.
/// Returns the issue rows the API reports; an empty list means `valid: true`.
fn model_config_issues(raw_config: &Value, known_models: &[String]) -> Vec<Value> {
    let mut issues = Vec::new();
    let Some(object) = raw_config.as_object() else {
        issues.push(config_issue(
            "invalid_config",
            "config",
            "the model configuration must be a JSON object".into(),
        ));
        return issues;
    };
    for key in object.keys() {
        if !MODEL_CONFIG_KEYS.contains(&key.as_str()) {
            issues.push(config_issue(
                "unknown_field",
                key,
                format!(
                    "`{key}` is not a model configuration field (allowed: {})",
                    MODEL_CONFIG_KEYS.join(", ")
                ),
            ));
        }
    }
    match object.get("primary") {
        None | Some(Value::Null) => {}
        Some(Value::String(primary)) => {
            if !primary.trim().is_empty() {
                model_reference_issues("primary", primary, known_models, &mut issues);
            }
        }
        Some(_) => issues.push(config_issue(
            "invalid_type",
            "primary",
            "primary must be a model name string".into(),
        )),
    }
    match object.get("fallbacks") {
        None | Some(Value::Null) => {}
        Some(Value::Array(fallbacks)) => {
            if fallbacks.len() > MAX_FALLBACKS {
                issues.push(config_issue(
                    "too_many_fallbacks",
                    "fallbacks",
                    format!(
                        "at most {MAX_FALLBACKS} fallbacks are supported; got {}",
                        fallbacks.len()
                    ),
                ));
            }
            for (index, fallback) in fallbacks.iter().enumerate() {
                match fallback {
                    Value::String(reference) => model_reference_issues(
                        &format!("fallbacks[{index}]"),
                        reference,
                        known_models,
                        &mut issues,
                    ),
                    _ => issues.push(config_issue(
                        "invalid_type",
                        &format!("fallbacks[{index}]"),
                        "each fallback must be a model name string".into(),
                    )),
                }
            }
        }
        Some(_) => issues.push(config_issue(
            "invalid_type",
            "fallbacks",
            "fallbacks must be an array of model names".into(),
        )),
    }
    if let Some(sampling) = object.get("sampling") {
        sampling_issues(sampling, &mut issues);
    }
    if let Some(counsel) = object.get("counsel") {
        counsel_issues(counsel, known_models, &mut issues);
    }
    if let Some(mixture) = object.get("mixture") {
        mixture_issues(mixture, known_models, &mut issues);
    }
    issues
}

/// The fallback chain the router actually falls back to for the selected
/// primary model: the `[[models]]` entry's chain, reached through the
/// canonical alias resolver rather than a second id-matching rule.
fn primary_model_fallbacks(config: &phoenix_config::Config, primary: Option<&str>) -> Vec<String> {
    let Some(model_id) = primary.and_then(|primary| config.resolve_model_id(primary)) else {
        return Vec::new();
    };
    config
        .models
        .iter()
        .find(|model| model.id == model_id)
        .map(|model| model.fallbacks.clone())
        .unwrap_or_default()
}

/// The model-config envelope one bot read, save or preview answers with: the
/// stored block, the model it resolves to and the issues that block carries.
fn resolve_model_config_envelope(
    bot_name: &str,
    bot_model: Option<&str>,
    raw_config: Value,
    config: &phoenix_config::Config,
) -> Value {
    // One precedence owner for the effective model, shared with dispatch:
    // request (none in a preview) > stored primary > bot.model > default.
    // `custom_agent` is a bot-profile level this model-config surface does
    // not carry. The owner also normalizes each level: surrounding whitespace
    // is not part of a model id and `inherit`/blank are not answers.
    let resolved_primary = phoenix_bot::ResolvedBotModel::resolve(
        None,
        raw_config.get("primary").and_then(Value::as_str),
        bot_model,
        None,
    );
    let primary = resolved_primary.model;
    let primary_source = resolved_primary.source;

    let mut known_models: Vec<String> =
        config.models.iter().map(|model| model.id.clone()).collect();
    known_models.sort();

    let (fallbacks, fallbacks_source) = match raw_config.get("fallbacks").and_then(Value::as_array)
    {
        Some(entries) => {
            let fallbacks = entries
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|entry| !entry.is_empty())
                .map(str::to_string)
                .collect();
            (fallbacks, "bot.model_config")
        }
        None => (
            primary_model_fallbacks(config, primary.as_deref()),
            "primary_model",
        ),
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

    let issues = model_config_issues(&raw_config, &known_models);
    let valid = issues.is_empty();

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
                "max_fallbacks": MAX_FALLBACKS,
                "max_mixture_references": MAX_MIXTURE_REFERENCES,
                "max_counsel_members": MAX_COUNSEL_MEMBERS,
                "max_counsel_rounds": MAX_COUNSEL_ROUNDS,
                "max_mixture_workers": MAX_MIXTURE_WORKERS,
                "mixture_strategies": MIXTURE_STRATEGIES,
            }
        },
        "issues": issues,
        "valid": valid,
        "known_models": known_models,
    })
}

/// The stored model block for one bot, looked up by id then by name.
///
/// A failed read stays an error: answering "no stored config" would let the
/// next save replace keys that were merely unreadable.
async fn stored_model_config<F>(
    by_id: phoenix_core::Result<Option<BotModelConfigRow>>,
    by_name: F,
) -> phoenix_core::Result<Option<BotModelConfigRow>>
where
    F: std::future::Future<Output = phoenix_core::Result<Option<BotModelConfigRow>>>,
{
    match by_id? {
        Some(row) => Ok(Some(row)),
        None => by_name.await,
    }
}

/// The keys one bot's model configuration may live under, in read preference
/// order: the canonical id first, then the legacy name.
///
/// Read, write and delete share this one order (the same id-then-name order
/// the inbox resolves a bot handle with): a save is written under the first
/// key, so a legacy row under either key can never shadow it, and a delete
/// clears both.
fn model_config_keys<'a>(bot_id: &'a str, bot_name: &'a str) -> [&'a str; 2] {
    [bot_id, bot_name]
}

/// The row a model-config save stores.
fn model_config_row(
    bot_id: &str,
    bot_name: &str,
    primary_model: String,
    params: String,
    updated_at: String,
) -> BotModelConfigRow {
    // Save under the same key the read prefers (the canonical id): a save
    // under the legacy name would be shadowed by an older id-keyed row.
    let [canonical, _legacy] = model_config_keys(bot_id, bot_name);
    BotModelConfigRow {
        bot_name: canonical.to_owned(),
        model: primary_model,
        provider: None,
        params,
        updated_at,
    }
}

/// Decode one stored row's params.
///
/// Corrupt JSON is an error, not an empty block: a save built from "empty"
/// would overwrite the very keys this build could not read.
fn stored_model_config_json(row: Option<BotModelConfigRow>) -> phoenix_core::Result<Value> {
    match row {
        Some(row) => serde_json::from_str::<Value>(&row.params).map_err(|error| {
            phoenix_core::PhoenixError::Storage(format!(
                "the stored model configuration for `{}` is unreadable: {error}",
                row.bot_name
            ))
        }),
        None => Ok(json!({})),
    }
}

async fn bot_model_config(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };

    // An unreadable or corrupt stored block is an error, never an empty one:
    // answering `{}` would let the next save replace the keys this read could
    // not see.
    let [by_id, by_name] = model_config_keys(&bot.id, &bot.name);
    let stored = match stored_model_config(
        state.bot_config().get_model_config(by_id).await,
        state.bot_config().get_model_config(by_name),
    )
    .await
    {
        Ok(stored) => stored,
        Err(error) => return phoenix_error(error),
    };
    let raw_config = match stored_model_config_json(stored) {
        Ok(config) => config,
        Err(error) => return phoenix_error(error),
    };

    Json(resolve_model_config_envelope(
        &bot.name,
        bot.model.as_deref(),
        raw_config,
        &state.config,
    ))
    .into_response()
}

async fn set_bot_model_config(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };

    let raw_config = if let Some(cfg) = body.get("config").and_then(|v| v.as_object()) {
        Value::Object(cfg.clone())
    } else if body.is_object()
        && !body
            .as_object()
            .is_some_and(|object| object.contains_key("model"))
    {
        body.clone()
    } else {
        let mut obj = serde_json::Map::new();
        if let Some(m) = body.get("model").and_then(|v| v.as_str()) {
            obj.insert("primary".to_string(), Value::String(m.to_string()));
        }
        Value::Object(obj)
    };

    let envelope = resolve_model_config_envelope(
        &bot.name,
        bot.model.as_deref(),
        raw_config.clone(),
        &state.config,
    );
    if envelope["valid"] != json!(true) {
        // Fail closed: an unknown model, an unknown field or a
        // credential-shaped sampling key is refused, never stored.
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "detail": {
                    "message": "The model configuration was rejected.",
                    "issues": envelope["issues"].clone(),
                }
            })),
        )
            .into_response();
    }

    let primary_model = raw_config
        .get("primary")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|primary| !primary.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| bot.model.clone().unwrap_or_else(|| "inherit".into()));

    let config_row = model_config_row(
        &bot.id,
        &bot.name,
        primary_model,
        raw_config.to_string(),
        chrono::Utc::now().to_rfc3339(),
    );

    if let Err(error) = state.bot_config().set_model_config(&config_row).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
    }

    Json(envelope).into_response()
}

/// Delete both stored model-config keys (id and name).
///
/// The second delete is only attempted when the first succeeded, exactly like
/// the loop this replaces, and either failure is returned: `cleared: true` is
/// only ever built from `Ok(())`.
async fn clear_model_config_keys<F>(
    id_delete: phoenix_core::Result<bool>,
    name_delete: F,
) -> phoenix_core::Result<()>
where
    F: std::future::Future<Output = phoenix_core::Result<bool>>,
{
    id_delete?;
    name_delete.await?;
    Ok(())
}

async fn clear_bot_model_config(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    // Both keys are deleted because older rows were stored under either; a
    // failed delete is answered, never discarded.
    let [canonical, legacy] = model_config_keys(&bot.id, &bot.name);
    if let Err(error) = clear_model_config_keys(
        state.bot_config().delete_model_config(canonical).await,
        state.bot_config().delete_model_config(legacy),
    )
    .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message());
    }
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
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };

    let raw_config = if let Some(cfg) = body.get("config").and_then(|v| v.as_object()) {
        Value::Object(cfg.clone())
    } else {
        body.clone()
    };

    // Same envelope as the read: the preview reports the real issues instead
    // of a hard-coded `valid: true`.
    Json(resolve_model_config_envelope(
        &bot.name,
        bot.model.as_deref(),
        raw_config,
        &state.config,
    ))
    .into_response()
}

/// The routine list a read route answers with.
///
/// A failed read keeps its own message as a server error: answering an empty
/// list would claim the bot simply has no routines.
fn routine_read_answer(
    bot: &str,
    result: phoenix_core::Result<Vec<BotRoutineRow>>,
) -> Result<Vec<BotRoutineRow>, Response> {
    result.map_err(|error| {
        api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "could not read routines for `{bot}`: {}",
                error.public_message()
            ),
        )
    })
}

/// The routine-store key for one resolved bot: its canonical id, so an
/// id-addressed and a name-addressed route resolve to the same key.
fn routine_owner(bot: &BotRow) -> &str {
    &bot.id
}

async fn bot_routines(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    if let Err(response) = bot_or_error(&state, &bot_id).await {
        return response;
    }
    let routines = match routine_read_answer(
        &bot_id,
        state.bot_config().list_routines(&bot_id).await,
    ) {
        Ok(routines) => routines,
        Err(response) => return response,
    };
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
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
    }
    (StatusCode::CREATED, Json(routine_json(&routine))).into_response()
}

async fn get_bot_routine(
    State(state): State<AppState>,
    Path((bot_id, routine_name)): Path<(String, String)>,
) -> Response {
    match state.bot_config().get_routine(&bot_id, &routine_name).await {
        Ok(Some(routine)) => Json(routine_json(&routine)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "routine not found"),
        Err(error) => phoenix_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateRoutine {
    #[serde(default)]
    steps: Option<Vec<String>>,
    #[serde(default)]
    trigger: Option<Value>,
    #[serde(default)]
    state: Option<String>,
}

async fn update_bot_routine(
    State(state): State<AppState>,
    Path((bot_id, routine_name)): Path<(String, String)>,
    Json(body): Json<UpdateRoutine>,
) -> Response {
    let mut routine = match state.bot_config().get_routine(&bot_id, &routine_name).await {
        Ok(Some(routine)) => routine,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "routine not found"),
        Err(error) => return phoenix_error(error),
    };
    if let Some(steps) = body.steps {
        routine.steps = serde_json::to_string(&steps).unwrap_or_else(|_| "[]".into());
    }
    if let Some(trigger) = body.trigger {
        routine.trigger = trigger.to_string();
    }
    if let Some(next_state) = body.state {
        let next_state = next_state.trim();
        if next_state.is_empty() || next_state.len() > 64 {
            return api_error(
                StatusCode::BAD_REQUEST,
                "routine state must contain 1 to 64 bytes",
            );
        }
        routine.state = next_state.to_owned();
    }
    routine.updated_at = Some(chrono::Utc::now().to_rfc3339());
    match state.bot_config().update_routine(&routine).await {
        Ok(true) => Json(routine_json(&routine)).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "routine not found"),
        Err(error) => phoenix_error(error),
    }
}

/// The delete answer: the routine was removed, and no scheduler task existed
/// to retire (a routine has no task record in this build).
fn routine_deletion_json(routine_name: &str) -> Value {
    json!({
        "routine": routine_name,
        "removed": true,
        "task_deletion": "no_task_recorded",
    })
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
        // A routine has no scheduler task in this build, so the answer says so
        // instead of an empty 204 body the panel could only read as
        // "the task's disposal was not reported".
        Ok(true) => Json(routine_deletion_json(&routine_name)).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "routine not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The schedule fields a routine stores: the UI nests them under
/// `trigger.spec`, older clients write them flat on the trigger.
fn routine_schedule_spec(trigger: &Value) -> &Value {
    trigger
        .get("spec")
        .filter(|spec| spec.is_object())
        .unwrap_or(trigger)
}

/// The interval in seconds, from either the nested spec or the flat trigger.
fn routine_interval_seconds(trigger: &Value, spec: &Value) -> Option<u64> {
    ["every_seconds", "interval_seconds"]
        .iter()
        .find_map(|key| spec.get(*key).or_else(|| trigger.get(*key)))
        .and_then(Value::as_u64)
        .filter(|seconds| *seconds > 0)
}

/// Cron due: the next fire after the last run has passed. `None` when the
/// trigger carries no cron expression, so the legacy daily comparison applies.
fn routine_cron_due(
    trigger: &Value,
    spec: &Value,
    last_stamp: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<(bool, String)> {
    let expression = spec
        .get("cron")
        .or_else(|| trigger.get("cron"))?
        .as_str()?
        .trim();
    if expression.is_empty() {
        return None;
    }
    let timezone = trigger
        .get("timezone")
        .or_else(|| spec.get("timezone"))
        .and_then(Value::as_str)
        .unwrap_or("UTC");
    let schedule = match phoenix_scheduler_cron::cron::CronSchedule::parse(expression, timezone) {
        Ok(schedule) => schedule,
        Err(error) => return Some((false, format!("cron trigger is invalid: {error}"))),
    };
    match schedule.next_after(last_stamp) {
        Some(next) => Some((
            next <= now,
            format!("cron `{expression}` ({timezone}), next run {next}"),
        )),
        None => Some((false, format!("cron `{expression}` never fires"))),
    }
}

fn routine_is_due(routine: &BotRoutineRow, now: chrono::DateTime<chrono::Utc>) -> (bool, String) {
    let trigger: Value = serde_json::from_str(&routine.trigger).unwrap_or(Value::Null);
    let spec = routine_schedule_spec(&trigger);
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
            let Some(seconds) = routine_interval_seconds(&trigger, spec) else {
                return (false, "interval trigger has no every_seconds".into());
            };
            let elapsed = now.timestamp() - last_stamp.timestamp();
            (
                elapsed >= i64::try_from(seconds).unwrap_or(i64::MAX),
                format!("every {seconds}s, last run {last}"),
            )
        }
        "cron" => match routine_cron_due(&trigger, spec, last_stamp, now) {
            Some(answer) => answer,
            None => {
                let last_day = last_stamp.format("%Y-%m-%d").to_string();
                let today = now.format("%Y-%m-%d").to_string();
                (last_day != today, format!("daily trigger, last run {last}"))
            }
        },
        "daily" => {
            let last_day = last_stamp.format("%Y-%m-%d").to_string();
            let today = now.format("%Y-%m-%d").to_string();
            (last_day != today, format!("daily trigger, last run {last}"))
        }
        other => (false, format!("unknown trigger kind '{other}'")),
    }
}

async fn bot_routines_due(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Query(query): Query<super::workforce::LimitQuery>,
) -> Response {
    if let Err(response) = bot_or_error(&state, &bot_id).await {
        return response;
    }
    let routines = match routine_read_answer(
        &bot_id,
        state.bot_config().list_routines(&bot_id).await,
    ) {
        Ok(routines) => routines,
        Err(response) => return response,
    };
    let now = chrono::Utc::now();
    let mut rows: Vec<Value> = routines
        .iter()
        .map(|routine| {
            let (due, reason) = routine_is_due(routine, now);
            let mut value = routine_json(routine);
            value["due"] = json!(due);
            value["due_reason"] = json!(reason);
            value
        })
        .collect();
    // `?limit=` is declared by the scheduler client, so it is honoured with the
    // same rule as every other list route instead of being silently ignored.
    rows.truncate(query.resolve(100));
    let due_count = rows.iter().filter(|row| row["due"] == json!(true)).count();
    Json(json!({
        "bot": bot_id,
        "routines": rows,
        "due_count": due_count,
        "count": rows.len(),
    }))
    .into_response()
}

async fn run_bot_routine(
    State(state): State<AppState>,
    Path((bot_id, routine_name)): Path<(String, String)>,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let routines = match state.bot_config().list_routines(routine_owner(&bot)).await {
        Ok(routines) => routines,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    let routine = match routines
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
            format!(
                "routine '{routine_name}' is {} and cannot run",
                routine.state
            ),
        );
    }
    let steps: Value = match serde_json::from_str(&routine.steps) {
        Ok(steps) => steps,
        Err(error) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("routine '{}' has unreadable steps: {error}", routine.name),
            )
        }
    };
    let topic = format!("routine:{}", routine.name);
    let content = format!(
        "Routine '{}' is due. Steps: {}",
        routine.name,
        serde_json::to_string(&steps).unwrap_or_else(|_| "[]".into())
    );
    let payload = json!({ "routine": routine.name, "steps": steps });
    let delivered = match state
        .store
        .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
            swarm_id: None,
            topic: Some(&topic),
            from_bot: "scheduler",
            to_bot: Some(bot.name.as_str()),
            kind: Some("routine"),
            content: &content,
            payload: Some(&payload),
            correlation_id: None,
        })
        .await
    {
        Ok(delivered) => delivered,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    };
    let ran_at = chrono::Utc::now().to_rfc3339();
    if let Err(error) = state
        .bot_config()
        .mark_routine_run(routine_owner(&bot), &routine.name, &ran_at)
        .await
    {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
    }
    // The routine itself has already run; a channel-notification failure is
    // reported beside the success, never turned into a false "not delivered"
    // and never silently dropped.
    let mut channel_warnings: Vec<String> = Vec::new();
    let bound_channels: Vec<String> = match state
        .store
        .kv_get(&format!("bot.channels.v1:{}", bot.id))
        .await
    {
        Ok(Some(raw)) => match serde_json::from_str(&raw) {
            Ok(channels) => channels,
            Err(error) => {
                channel_warnings.push(format!("the bot's bound channels are unreadable: {error}"));
                Vec::new()
            }
        },
        Ok(None) => Vec::new(),
        Err(error) => {
            channel_warnings.push(format!(
                "the bot's bound channels could not be read: {}",
                error.public_message()
            ));
            Vec::new()
        }
    };
    if !bound_channels.is_empty() {
        let manager = state.channels.read().await;
        for channel_id in &bound_channels {
            let binding_key = format!("channel.bot_binding.v1:{channel_id}");
            let raw = match state.store.kv_get(&binding_key).await {
                Ok(raw) => raw,
                Err(error) => {
                    channel_warnings.push(format!(
                        "the binding for channel `{channel_id}` could not be read: {}",
                        error.public_message()
                    ));
                    continue;
                }
            };
            let Some(binding) = raw.and_then(|raw| {
                serde_json::from_str::<crate::routes::parity::channels_ext::ChannelBotBinding>(&raw)
                    .ok()
            }) else {
                continue;
            };
            let Some(chat_id) = binding.default_thread_id.as_deref() else {
                continue;
            };
            let target =
                phoenix_channels::ChannelTarget::new(channel_id.clone(), chat_id.to_string());
            if let Err(error) = manager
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
                .await
            {
                channel_warnings.push(format!(
                    "the routine notice for channel `{channel_id}` was not queued: {error}"
                ));
            }
        }
        if let Err(error) = manager.flush_outbox().await {
            channel_warnings.push(format!("the channel outbox could not be flushed: {error}"));
        }
    }
    Json(json!({
        "delivered": delivered.id,
        "bot": bot.name,
        "routine": routine.name,
        "ran_at": ran_at,
        "channel_warnings": channel_warnings,
    }))
    .into_response()
}

async fn bot_state(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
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
    let performance = match state.bot_service().get_performance(&bot_id).await {
        Ok(performance) => performance,
        Err(error) => {
            if error.contains("not found") {
                return api_error(StatusCode::NOT_FOUND, "bot not found");
            }
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error);
        }
    };
    let routines = match routine_read_answer(
        &performance.bot_name,
        state.bot_config().list_routines(&performance.bot_name).await,
    ) {
        Ok(routines) => routines,
        Err(response) => return response,
    };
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
    // Unknown handles are a 404 here like every other per-bot read. Group
    // membership is keyed by the bot's canonical name, so resolve first.
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let groups = state
        .store
        .list_groups(None, 1000)
        .await
        .unwrap_or_default();
    let mut data = Vec::new();
    for group in groups {
        if state
            .store
            .is_group_member(&group.id, &bot.name)
            .await
            .unwrap_or(false)
        {
            data.push(json!({"id": group.id, "name": group.name}));
        }
    }
    Json(json!({
        "bot": bot.name,
        "rooms": Vec::<Value>::new(),
        "unreadable": Vec::<Value>::new(),
        "rooms_checked": 0,
        "data": data,
    }))
    .into_response()
}

async fn bot_working(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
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
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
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

/// The answer to a bot control verb.
///
/// The success body is only built from the value the verb actually produced.
/// A failed verb answers its own error and can never carry the success claim
/// (`escalated`, `takeover_active`, ...) that the operator would act on.
fn control_verb_answer<T>(
    outcome: phoenix_core::Result<T>,
    success: impl FnOnce(&T) -> Value,
) -> Response {
    match outcome {
        Ok(value) => Json(success(&value)).into_response(),
        Err(error) => phoenix_error(error),
    }
}

async fn bot_escalate(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let reason = body.get("reason").and_then(Value::as_str).unwrap_or("");
    if reason.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the reason is required");
    }
    // Escalation is only real once the bot is actually paused: answering
    // `escalated: true` after a discarded pause would tell the operator a
    // runaway bot was stopped while it keeps running.
    control_verb_answer(
        state.bots().pause_bot(&bot_id, reason, "operator").await,
        |bot| {
            json!({
                "bot_id": bot.id,
                "escalated": true,
                "reason": reason,
                "bot_state": bot.state,
                "paused_at": bot.paused_at,
            })
        },
    )
}

async fn bot_evolve(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };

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
        .filter(|event| event.kind.contains("error") || event.kind.contains("fail"))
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
        focus.push(
            "no runs recorded yet — the first evolution lands after the bot has worked".into(),
        );
    }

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
            let mut evolved = if soul.trim().is_empty() {
                "## Evolution notes".to_string()
            } else {
                format!(
                    "

## Evolution notes (auto-draft, {} runs measured)
",
                    usage.runs
                )
            };
            for item in &focus {
                evolved.push_str(&format!(
                    "- {item}
"
                ));
            }
            if focus.is_empty() {
                evolved.push_str("- No adverse signals detected. Hold the current soul and measure again after the next work window.
");
            }
            format!(
                "{}
{}",
                soul.trim(),
                evolved
            )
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
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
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
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

async fn clone_bot(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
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
    let capabilities = parse_list(&clone.capabilities);
    let toolsets = parse_list(&clone.toolsets);
    let skills = parse_list(&clone.skills);
    match state
        .store
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: &clone.name,
            display_name: clone.display_name.as_deref(),
            role: &clone.role,
            soul: clone.soul.as_deref(),
            model: clone.model.as_deref(),
            department: Some(&clone.department),
            capabilities: &capabilities,
            toolsets: &toolsets,
            skills: &skills,
            budget: None,
            max_concurrency: clone.max_concurrency as u32,
            metadata: None,
            actor: "operator",
        })
        .await
    {
        Ok(row) => (StatusCode::CREATED, Json(bot_json(&row))).into_response(),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

async fn clone_bot_engine(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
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
    if let Err(response) = bot_or_error(&state, &bot_id).await {
        return response;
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
    if let Err(response) = bot_or_error(&state, &bot_id).await {
        return response;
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
    if let Err(response) = bot_or_error(&state, &bot_id).await {
        return response;
    }
    let steps = body
        .get("steps")
        .and_then(Value::as_array)
        .map(|steps| steps.len())
        .unwrap_or(0);
    Json(json!({"bot_id": bot_id, "steps": steps, "started": true})).into_response()
}

async fn bot_soul_backfill(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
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
    if let Err(response) = bot_or_error(&state, &bot_id).await {
        return response;
    }
    let to_bot = body.get("to_bot").and_then(Value::as_str).unwrap_or("");
    if to_bot.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "the recipient is required");
    }
    Json(json!({"bot_id": bot_id, "to_bot": to_bot, "handoff": true})).into_response()
}

/// Versioned seed for a bot's canonical chat thread id.
///
/// Deriving the id from the bot's durable id (instead of minting a random one)
/// is what makes the canonical thread idempotent: concurrent first reads and
/// process restarts all converge on the same thread record, so a bot has
/// exactly one canonical chat thread.
const BOT_CANONICAL_THREAD_SEED_PREFIX: &str = "bot.canonical_thread.v1:";

fn canonical_bot_thread_id(bot_id: &str) -> ThreadId {
    let seed = format!("{BOT_CANONICAL_THREAD_SEED_PREFIX}{bot_id}");
    ThreadId::from_uuid(uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        seed.as_bytes(),
    ))
}

/// Ensure the bot's canonical chat thread exists and stays bound to the bot.
///
/// The persisted thread `bot_id` is the durable bot -> thread link the chat
/// surfaces route on, so re-setting it is an idempotent update that also
/// repairs a thread whose binding was lost. `create_thread` is only called
/// when the deterministic record is absent, so an existing thread is never
/// overwritten.
async fn ensure_canonical_bot_thread(
    state: &AppState,
    bot: &phoenix_storage_surrealdb::BotRow,
) -> phoenix_core::Result<ThreadId> {
    let thread_id = canonical_bot_thread_id(&bot.id);
    if state.store.get_thread(thread_id).await?.is_none() {
        state
            .store
            .create_thread(thread_id, Some(&format!("{} chat", bot.name)), None)
            .await?;
    }
    if !state
        .store
        .set_thread_bot(&thread_id.to_string(), &bot.id)
        .await?
    {
        return Err(phoenix_core::PhoenixError::NotFound {
            entity: "thread",
            id: thread_id.to_string(),
        });
    }
    Ok(thread_id)
}

/// How many stored messages the fallback read pulls when the typed
/// conversation repository is not bound. The store's message read is
/// oldest-first, so the newest rows are only reachable by reading a window and
/// taking its tail; the answer reports when that window filled.
const CHAT_HISTORY_READ_WINDOW: usize = 5000;

/// The readable text of one stored message: text parts joined, and any other
/// part kind named in brackets so a tool call is not silently dropped.
fn message_body(parts: &Value) -> String {
    match parts {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(text) => Some(text.clone()),
                Value::Object(fields) => fields
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| {
                        fields
                            .get("type")
                            .and_then(Value::as_str)
                            .map(|kind| format!("[{kind}]"))
                    }),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// One canonical-thread message in the shape the detail page renders
/// (`sender` / `body` / `created_at`) while keeping the stored row's own fields
/// (`role`, `parts`, `run_id`, ...) beside them.
fn chat_message_json(row: MessageRow) -> Value {
    let mut value = phoenix_agent::runs_surface::message_json(row);
    let parts = value.get("parts").cloned().unwrap_or(Value::Null);
    let sender = value
        .get("name")
        .filter(|name| !name.is_null())
        .or_else(|| value.get("role"))
        .cloned()
        .unwrap_or(Value::Null);
    if let Value::Object(fields) = &mut value {
        fields.insert("sender".into(), sender);
        fields.insert("body".into(), json!(message_body(&parts)));
    }
    value
}

/// The newest messages of one thread, oldest-first, plus whether the read
/// window filled (so "recent" is never silently a prefix of the oldest rows).
async fn recent_thread_messages(
    state: &AppState,
    principal: &Principal,
    thread_id: ThreadId,
    limit: usize,
) -> phoenix_core::Result<(Vec<MessageRow>, bool)> {
    if let Some(repository) = state.conversation_repository.as_ref() {
        let owner = memory_owner_for_principal(principal);
        let rows = repository
            .scoped_to(&owner)
            .list_recent_messages(thread_id, limit)
            .await?;
        return Ok((rows, false));
    }
    let rows = state
        .store
        .list_messages(thread_id, CHAT_HISTORY_READ_WINDOW)
        .await?;
    let truncated = rows.len() == CHAT_HISTORY_READ_WINDOW;
    let start = rows.len().saturating_sub(limit);
    Ok((rows[start..].to_vec(), truncated))
}

async fn bot_chat(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
    principal: crate::Principal,
    Query(query): Query<super::workforce::LimitQuery>,
) -> Response {
    let bot = match bot_or_error(&state, &bot_id).await {
        Ok(bot) => bot,
        Err(response) => {
            // The exact handle did not resolve. A case-insensitive handle is
            // still tried, but only for a real not-found: a storage failure
            // keeps its own answer.
            if response.status() != StatusCode::NOT_FOUND {
                return response;
            }
            let all_bots = match state.store.list_bots(None, None, 1000).await {
                Ok(bots) => bots,
                Err(error) => {
                    return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message())
                }
            };
            match all_bots
                .into_iter()
                .find(|b| b.id == bot_id || b.name.eq_ignore_ascii_case(&bot_id))
            {
                Some(b) => b,
                None => return api_error(StatusCode::NOT_FOUND, "bot not found"),
            }
        }
    };
    let canonical_thread = match ensure_canonical_bot_thread(&state, &bot).await {
        Ok(thread_id) => thread_id,
        Err(error) => return phoenix_error(error),
    };
    let limit = query.resolve(50);
    let (rows, truncated) =
        match recent_thread_messages(&state, &principal, canonical_thread, limit).await {
            Ok(read) => read,
            Err(error) => return phoenix_error(error),
        };
    let recent: Vec<Value> = rows.into_iter().map(chat_message_json).collect();
    Json(json!({
        "bot_id": bot.id,
        "bot_name": bot.name,
        "canonical_thread_id": canonical_thread.to_string(),
        // Thread message rows carry no read marker, so thread unread is NOT
        // measured: the field is null, never a literal zero, and the basis
        // says where unread is actually counted (the bot inbox).
        "unread_count": Value::Null,
        "unread_basis": "thread messages carry no read marker; unread direct messages are counted by the bot inbox",
        "recent": recent,
        "recent_count": recent.len(),
        "recent_truncated": truncated,
        "recent_basis": "newest messages of the canonical thread, oldest first",
        "soul": bot.soul,
        "role": bot.role,
    }))
    .into_response()
}

/// The DM request contract, published once.
///
/// The route reads `to` (aliases `target` / `recipient`) and `message` (alias
/// `content`). The schema advertises exactly those canonical names - it used to
/// advertise `content` while the route required `message` - and lists the
/// accepted aliases beside each field instead of publishing a second name.
fn dm_schema_fields() -> Value {
    json!({
        "fields": {
            "to": {"type": "string", "required": true, "aliases": ["target", "recipient"]},
            "message": {
                "type": "string",
                "required": true,
                "maxLength": phoenix_core::MAX_MESSAGE_CHARS,
                "aliases": ["content"],
            },
            "kind": {
                "type": "string",
                "enum": ["note", "observation", "status", "question", "handoff", "report", "decision"],
            },
        }
    })
}

async fn bot_dm_schema(State(_state): State<AppState>) -> Response {
    Json(dm_schema_fields()).into_response()
}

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

/// Apply every declared filter to a page of bot events.
///
/// `actor` and `target` both name a subject by handle or record id, resolved
/// against the roster so a handle filter also matches events stored under the
/// bot's record id. `event_type` matches the event kind case-insensitively.
/// An unresolvable reference still filters (it just matches less), so a typo
/// yields an empty page instead of silently returning everything.
fn retain_matching_events(
    events: &mut Vec<WorkforceEventRow>,
    bots: &[BotRow],
    actor: Option<&str>,
    event_type: Option<&str>,
    target: Option<&str>,
) {
    let subjects = |reference: &str| -> Vec<String> {
        let reference = reference.trim();
        if reference.is_empty() {
            return Vec::new();
        }
        bots.iter()
            .filter(|bot| {
                bot.id.eq_ignore_ascii_case(reference) || bot.name.eq_ignore_ascii_case(reference)
            })
            .flat_map(|bot| [bot.id.to_lowercase(), bot.name.to_lowercase()])
            .collect()
    };
    if let Some(actor) = actor {
        let actor = actor.trim().to_lowercase();
        let actor_aliases = subjects(&actor);
        events.retain(|event| {
            event
                .actor
                .as_deref()
                .is_some_and(|value| value.eq_ignore_ascii_case(&actor))
                || event.entity_id.eq_ignore_ascii_case(&actor)
                || actor_aliases
                    .iter()
                    .any(|alias| event.entity_id.eq_ignore_ascii_case(alias))
        });
    }
    if let Some(event_type) = event_type {
        events.retain(|event| event.kind.eq_ignore_ascii_case(event_type.trim()));
    }
    if let Some(target) = target {
        let target = target.trim().to_lowercase();
        let target_aliases = subjects(&target);
        events.retain(|event| {
            event.entity_id.eq_ignore_ascii_case(&target)
                || target_aliases
                    .iter()
                    .any(|alias| event.entity_id.eq_ignore_ascii_case(alias))
        });
    }
}

async fn bot_events(
    State(state): State<AppState>,
    Query(query): Query<BotEventsFilterQuery>,
) -> Response {
    let limit = super::workforce::resolved_limit(query.limit, 100);
    let bots = match state.store.list_bots(None, None, 1000).await {
        Ok(bots) => bots,
        Err(error) => return phoenix_error(error),
    };
    let mut events = Vec::new();
    for bot in &bots {
        let bot_events = match state.store.bot_events(&bot.id, limit).await {
            Ok(events) => events,
            Err(error) => return phoenix_error(error),
        };
        events.extend(bot_events);
    }
    events.sort_by(|left, right| right.created_at.cmp(&left.created_at));

    retain_matching_events(
        &mut events,
        &bots,
        query.actor.as_deref(),
        query.event_type.as_deref(),
        query.target.as_deref(),
    );

    events.truncate(limit);
    let events_json: Vec<Value> = events
        .iter()
        .map(|event| {
            json!({
                "id": event.id,
                "entity_kind": event.entity_kind,
                "entity_id": event.entity_id,
                // The event's subject: what `?target=` filters on and what the
                // detail page renders. For bot events it is the bot's id.
                "target": event.entity_id,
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
    let bots = match state.store.list_bots(None, None, 1000).await {
        Ok(bots) => bots,
        Err(error) => return phoenix_error(error),
    };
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
    let bot = match bot_or_error(&state, bot_id).await {
        Ok(bot) => bot,
        Err(response) => return response,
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

const SWARM_DEFAULT_DECLARED_SECONDS: f64 = 15.0;

const SWARM_STRAGGLER_FACTOR: f64 = 2.5;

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

fn swarm_duration_seconds(started_at: Option<&str>, ended_at: Option<&str>) -> Option<f64> {
    let start = chrono::DateTime::parse_from_rfc3339(started_at?).ok()?;
    let end = chrono::DateTime::parse_from_rfc3339(ended_at?).ok()?;
    let seconds = (end.timestamp_millis() - start.timestamp_millis()) as f64 / 1000.0;
    (seconds > 0.0).then_some(seconds)
}

fn swarm_task_repo(state: &AppState, owner: &str) -> Result<Arc<dyn TaskRepository>, Response> {
    let repository = state.task_repository.clone().ok_or_else(|| {
        api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the durable task repository is not configured; select SurrealDB as the primary engine",
        )
    })?;
    Ok(repository.scoped_to(owner))
}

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
    // One source of truth: the kernel transition table decides terminality,
    // so a state with no outgoing transitions (e.g. blocked) can never be
    // omitted from a hand-written list again.
    TaskState::parse(state_word).is_some_and(|state| state.is_terminal())
}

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

    let lease_recovered = tasks.recover_expired_task_leases().await.unwrap_or(0);
    if lease_recovered > 0 {
        rows = tasks
            .list_tasks_by_goal(goal_id)
            .await
            .map_err(phoenix_error)?;
    }

    let max_failures = swarm_plan_u64(&plan, "max_consecutive_failures", 0);
    let failed_count = rows
        .iter()
        .filter(|row| row.state == TaskState::Failed.as_str())
        .count();
    if max_failures > 0 && failed_count as u64 >= max_failures {
        // A worker-owned task cannot be forced to `cancelled` by a plain state
        // write; the task repository's cancellation path is the one that owns
        // the transition (and cascades to descendants). Successes and refusals
        // are both reported instead of the refusal being dropped.
        let mut cancelled = Vec::new();
        let mut cancel_failed = Vec::new();
        for row in &rows {
            if matches!(
                row.state.as_str(),
                "pending" | "ready" | "waiting_dependency" | "retrying"
            ) {
                let Ok(task_id) = TaskId::from_str(&row.id) else {
                    cancel_failed.push(json!({
                        "task_id": row.id,
                        "error": "the task id is not canonical",
                    }));
                    continue;
                };
                match tasks.request_task_cancellation(task_id).await {
                    Ok(_status) => cancelled.push(row.id.clone()),
                    Err(error) => cancel_failed.push(json!({
                        "task_id": row.id,
                        "error": error.public_message(),
                    })),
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
        // The swarm transition above is the authoritative settlement. The goal
        // projection can still be refused by the storage layer (its state
        // whitelist does not accept `failed`); that refusal is reported, never
        // turned into a 500 that hides the settled cancellations.
        let goal_update = match tasks.update_goal_state(goal_id, GoalState::Failed).await {
            Ok(()) => json!({"requested": "failed", "applied": true}),
            Err(error) => {
                tracing::warn!(
                    swarm_id = %swarm.id,
                    %error,
                    "the budget-exhausted swarm's goal could not be marked failed"
                );
                json!({
                    "requested": "failed",
                    "applied": false,
                    "error": error.public_message(),
                })
            }
        };
        return Ok(json!({
            "status": "budget_exhausted",
            "swarm_id": swarm.id,
            "dispatched": [],
            "cancelled": cancelled,
            "cancel_failed": cancel_failed,
            "failed_tasks": failed_count,
            "max_consecutive_failures": max_failures,
            "goal": goal_update,
        }));
    }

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
    let mut requeue_refused: Vec<Value> = Vec::new();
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
            if elapsed > threshold * 2.0
                && (row.attempts as u64) < (row.max_attempts as u64)
                && swarm_plan_bool(&plan, "auto_replan")
            {
                // Running -> Pending is not a legal transition; the
                // lease-fenced worker path returns the claim to the queue
                // (Running -> Retrying, or Cancelled when a cancellation was
                // requested). The outcome is reported either way.
                let lease_owner = row
                    .owner_agent
                    .as_deref()
                    .map(str::trim)
                    .filter(|owner| !owner.is_empty());
                let outcome = match (TaskId::from_str(&row.id), lease_owner) {
                    (Ok(task_id), Some(lease_owner)) => {
                        tasks.release_task_claim(task_id, lease_owner).await
                    }
                    (Ok(_), None) => Err(phoenix_core::PhoenixError::Invalid(
                        "the running task carries no lease owner, so its claim cannot be released"
                            .into(),
                    )),
                    (Err(error), _) => Err(phoenix_core::PhoenixError::Invalid(error.to_string())),
                };
                match outcome {
                    Ok(()) => {
                        requeued.push(json!({
                            "task_id": row.id,
                            "title": row.title,
                            "state": "retrying",
                            "detail": "the claim was released through the lease-fenced worker path; the task is retrying for a second attempt and the first terminal result wins",
                        }));
                        if let Err(error) = swarms
                            .record_swarm_task_checkpoint(
                                &swarm.id,
                                &row.id,
                                "supervisor",
                                &format!(
                                    "speculative requeue: task {} straggled {:.0}s (threshold {:.0}s); its claim was released and the task is retrying",
                                    row.id, elapsed, threshold
                                ),
                                &json!([{"task_id": row.id, "elapsed_seconds": (elapsed * 1000.0).round() / 1000.0}]),
                            )
                            .await
                        {
                            tracing::warn!(
                                swarm_id = %swarm.id,
                                task_id = %row.id,
                                %error,
                                "the speculative-requeue checkpoint could not be recorded"
                            );
                        }
                    }
                    Err(error) => requeue_refused.push(json!({
                        "task_id": row.id,
                        "title": row.title,
                        "error": error.public_message(),
                    })),
                }
            }
        }
    }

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
            let (refreshed_rows, refreshed_deps) = swarm_task_graph(&tasks, goal_id).await?;
            rows = refreshed_rows;
            deps = refreshed_deps;
        }
    }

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
                blocked.push(task_id);
            }
        }
    }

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
        // The checkpoint journal requires a task that is actually assigned to
        // this swarm, so it is recorded against the first completed task (or
        // the first task when none completed) - never the swarm id. Its
        // outcome is reported instead of being discarded.
        let checkpoint_task_id = completed
            .first()
            .map(|row| row.id.clone())
            .or_else(|| rows.first().map(|row| row.id.clone()));
        let checkpoint_recorded = match checkpoint_task_id {
            Some(task_id) => match swarms
                .record_swarm_task_checkpoint(
                    &swarm.id,
                    &task_id,
                    "supervisor",
                    &format!(
                        "swarm finished: {} completed, {} failed/cancelled of {} task(s)",
                        completed.len(),
                        rows.len() - completed.len(),
                        rows.len()
                    ),
                    &json!([{"completed": completed.len(), "total": rows.len()}]),
                )
                .await
            {
                Ok(()) => true,
                Err(error) => {
                    tracing::warn!(
                        swarm_id = %swarm.id,
                        task_id = %task_id,
                        %error,
                        "the finished-swarm checkpoint could not be recorded"
                    );
                    false
                }
            },
            None => false,
        };
        let goal_state = if outcome == SwarmState::Failed {
            GoalState::Failed
        } else {
            GoalState::Completed
        };
        if let Err(error) = tasks.update_goal_state(goal_id, goal_state).await {
            tracing::warn!(swarm_id = %swarm.id, %error, "the finished swarm's goal state could not be updated");
        }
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
            "checkpoint_recorded": checkpoint_recorded,
            "swarm": swarm_json_route(&settled),
        }));
    }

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
        "requeue_refused": requeue_refused,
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

fn swarm_json_route(row: &phoenix_storage_surrealdb::SwarmRow) -> Value {
    json!({
        "id": row.id,
        "state": row.state,
        "result": row.result,
        "terminal_reason": row.terminal_reason,
        "ended_at": row.ended_at,
    })
}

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

#[derive(Debug, Deserialize)]
struct SwarmConsensusBody {
    votes: Vec<phoenix_orchestrator::consensus::ConsensusVote>,
    #[serde(default)]
    policy: Option<phoenix_orchestrator::consensus::ConsensusPolicy>,
}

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

async fn newest_swarm_consensus(state: &AppState, owner: &str, swarm_id: &str) -> Option<Value> {
    let ledger = state.capability_ledger.clone()?;
    let ledger = ledger.scoped_to(owner);
    let record_id = format!("cons_{}", &swarm_id[swarm_id.len().saturating_sub(16)..]);
    let record = ledger.get("swarm_consensus", &record_id).await.ok()??;
    Some(record.body)
}

pub async fn newest_swarm_consensus_body(
    state: &AppState,
    owner: &str,
    swarm_id: &str,
) -> Option<Value> {
    newest_swarm_consensus(state, owner, swarm_id).await
}

/// The recovery actions a planning goal offers for its bound swarms.
///
/// `None` means the goal is not a recovery candidate: it is not planning, or
/// live work (running/paused/aggregating) owns it. A never-started swarm
/// (`planning`) and a terminal one are residue, not live work, so the goal
/// stays visible for an explicit discard instead of being hidden forever.
fn swarm_recovery_actions(goal_state: &str, swarm_states: &[String]) -> Option<Vec<&'static str>> {
    if goal_state != GoalState::Planning.as_str() {
        return None;
    }
    let live = swarm_states
        .iter()
        .any(|state| match SwarmState::parse(state) {
            Some(SwarmState::Running | SwarmState::Paused | SwarmState::Aggregating) => true,
            Some(_) => false,
            // An unreadable state must not silently become discardable.
            None => true,
        });
    if live {
        return None;
    }
    Some(if swarm_states.is_empty() {
        vec!["register", "discard"]
    } else {
        vec!["discard"]
    })
}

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
        Ok(swarms) => {
            let mut by_goal: std::collections::BTreeMap<String, Vec<String>> =
                std::collections::BTreeMap::new();
            for swarm in swarms {
                by_goal.entry(swarm.goal_id).or_default().push(swarm.state);
            }
            by_goal
        }
        Err(error) => return phoenix_error(error),
    };
    let mut orphans = Vec::new();
    for goal in goals {
        let swarm_states = bound.get(&goal.id).cloned().unwrap_or_default();
        let Some(actions) = swarm_recovery_actions(&goal.state, &swarm_states) else {
            continue;
        };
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
            "swarm_count": swarm_states.len(),
            "swarm_states": swarm_states,
            "created_at": goal.created_at,
            "budget": goal.budget,
            "actions": actions,
        }));
    }
    ok(json!({
        "orphans": orphans,
        "count": orphans.len(),
        "note": "a planning goal is recoverable while no live swarm owns it: register recreates a missing swarm from the persisted graph, discard cancels never-started swarms and the goal",
    }))
}

#[derive(Debug, Deserialize)]
struct SwarmRecoveryBody {
    action: String,
}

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
                .create_swarm(phoenix_storage_surrealdb::SwarmSpec {
                    goal_id,
                    strategy: phoenix_storage_surrealdb::SwarmStrategy::GoalDag,
                    name: Some("Recovered coordinator swarm"),
                    max_concurrency: 8,
                    budget: None,
                    plan_summary: None,
                    members: &members,
                    actor: "recovery",
                })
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
            let bound = match swarms.list_swarms(Some(goal_id), None, 32).await {
                Ok(bound) => bound,
                Err(error) => return phoenix_error(error),
            };
            // Validate every bound swarm before mutating anything: a live swarm
            // must refuse the whole discard, not leave half of it cancelled.
            let mut to_cancel = Vec::new();
            for swarm in &bound {
                let Some(swarm_state) = SwarmState::parse(&swarm.state) else {
                    return conflict(format!(
                        "goal {goal_id} has swarm `{}` in unreadable state `{}`; refusing to discard it blindly",
                        swarm.id, swarm.state
                    ));
                };
                if swarm_state == SwarmState::Planning {
                    to_cancel.push(swarm.id.clone());
                } else if !swarm_state.is_terminal() {
                    return conflict(format!(
                        "goal {goal_id} has swarm `{}` in state `{}`; stop or finish it before discarding the goal",
                        swarm.id, swarm.state
                    ));
                }
            }
            let mut cancelled_swarms = Vec::new();
            for swarm_id in to_cancel {
                // A never-started swarm is residue: cancel it with a named
                // reason before the goal, so nothing can dispatch it later.
                if let Err(error) = swarms
                    .transition_swarm_state(
                        &swarm_id,
                        SwarmState::Cancelled,
                        "recovery",
                        Some("discarded before start"),
                    )
                    .await
                {
                    return phoenix_error(error);
                }
                cancelled_swarms.push(swarm_id);
            }
            match tasks
                .update_goal_state(goal_id, phoenix_core::GoalState::Cancelled)
                .await
            {
                Ok(()) => ok(json!({
                    "goal_id": goal_id.to_string(),
                    "action": "discard",
                    "cancelled": true,
                    "cancelled_swarms": cancelled_swarms,
                    "note": "the planning goal is cancelled and its task graph retained for audit; never-started swarms were cancelled with a named reason and no row was dispatched",
                })),
                Err(error) => phoenix_error(error),
            }
        }
        other => api_error(
            StatusCode::BAD_REQUEST,
            format!("unknown recovery action {other:?}; use register or discard"),
        ),
    }
}

/// One supervision sweep page: at most this many running swarms are ticked.
/// The response discloses the cap so a full page is never mistaken for a
/// complete sweep.
const SWARM_SUPERVISION_PAGE: usize = 32;

async fn swarm_supervise(State(state): State<AppState>, principal: crate::Principal) -> Response {
    let owner = crate::memory_owner_for_principal(&principal);
    let swarms = state.swarms().scoped_to(&owner);
    let running = match swarms
        .list_swarms(
            None,
            Some(SwarmState::Running.as_str()),
            SWARM_SUPERVISION_PAGE,
        )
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
        "cap": SWARM_SUPERVISION_PAGE,
        // A full page means older running swarms may exist beyond it.
        "truncated": running.len() >= SWARM_SUPERVISION_PAGE,
        "results": results,
        "note": "no internal background loop runs supervision; schedule this endpoint through a durable scheduled job to make it continuous",
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct SwarmExpandBody {
    #[serde(default)]
    new_tasks: Option<Vec<Value>>,
    #[serde(default)]
    parent_task_id: Option<String>,
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    reason: Option<String>,
}

struct SwarmExpansion {
    client_key: String,
    task_id: TaskId,
    row: TaskRow,
    dependencies: Vec<String>,
}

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
    if rows.len() + new_tasks.len() > 64 {
        return api_error(
            StatusCode::CONFLICT,
            "dynamic expansion exceeds the 64-task plan limit",
        );
    }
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

    let mut added_ids = Vec::with_capacity(new_rows.len());
    for row in &new_rows {
        if let Err(error) = tasks.insert_task(row).await {
            tracing::error!(swarm_id = %swarm.id, %error, "expansion task could not be inserted");
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!(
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
                format!(
                    "expansion dependencies could not be persisted; recover goal {} before retrying",
                    goal_id
                ),
            );
        }
    }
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
    let swarm = match crate::workforce::swarm_or_404(&state, &swarm_id, &principal).await {
        Ok(swarm) => swarm,
        Err(response) => return response,
    };
    let incidents = match state.store.list_swarm_incidents(&swarm.id).await {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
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
    let owner = crate::memory_owner_for_principal(&principal);
    let bots = match state
        .bots()
        .scoped_to(&owner)
        .list_bots(None, None, 1000)
        .await
    {
        Ok(bots) => bots,
        Err(error) => return phoenix_error(error),
    };
    // Membership order is preserved, but a member is only the leader when its
    // bot row exists and is dispatchable: an archived or paused member was
    // still named because only the membership state was read.
    let leader = members
        .iter()
        .filter(|member| member.state == "active")
        .find(|member| {
            bots.iter().any(|bot| {
                bot.id == member.bot_id
                    && bot.state != "archived"
                    && bot.archived_at.is_none()
                    && bot.paused_at.is_none()
            })
        })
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
    let messages = match state
        .store
        .list_agent_messages(Some(&swarm.id), None, 200)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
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

#[derive(Deserialize)]
struct SwarmEventsStreamQuery {
    timeout_seconds: Option<u64>,
    /// Resume cursor alias for clients that cannot set headers (the browser
    /// `EventSource` API): the same `<swarm_id>:<seq>` value as `Last-Event-ID`.
    #[serde(default, alias = "lastEventId")]
    last_event_id: Option<String>,
}

const SWARM_EVENT_STREAM_POLL_MS: u64 = 500;

const SWARM_EVENT_STREAM_WINDOW_SECONDS: u64 = 60;

/// How many events one reconnect may replay.
///
/// The repository answers the newest events up to this bound, so a cursor
/// older than the window cannot be reached; that case is labelled instead of
/// silently resuming in the middle of the journal.
const SWARM_EVENT_STREAM_REPLAY_LIMIT: usize = 500;

/// The SSE event id of the swarm event stream: `<swarm_id>:<seq>`.
///
/// The swarm identity is part of the id on purpose: a cursor is only
/// meaningful for the swarm whose journal produced it, so a stale id from
/// another swarm cannot silently skip this swarm's events.
fn swarm_event_stream_id(swarm_id: &str, seq: i64) -> String {
    format!("{swarm_id}:{seq}")
}

/// Parse a `Last-Event-ID` resume cursor for one swarm.
///
/// Returns `None` for a malformed value, a negative sequence, or a cursor
/// bound to a different swarm; the caller turns that into a client error
/// instead of replaying from an unrelated position.
fn parse_swarm_event_cursor(swarm_id: &str, value: &str) -> Option<i64> {
    let (cursor_swarm, seq) = value.rsplit_once(':')?;
    let seq = seq.parse::<i64>().ok()?;
    (cursor_swarm == swarm_id && seq >= 0).then_some(seq)
}

/// The number of events a bounded replay cannot reach, or `None` when the
/// window covers the cursor.
///
/// The repository answers the newest [`SWARM_EVENT_STREAM_REPLAY_LIMIT`]
/// events. A full window whose oldest event is past `cursor + 1` has dropped
/// the events in between; the stream then says so instead of pretending the
/// replay was complete.
fn swarm_replay_gap(cursor: i64, returned: usize, oldest_seq: Option<i64>) -> Option<i64> {
    if returned < SWARM_EVENT_STREAM_REPLAY_LIMIT {
        return None;
    }
    let oldest = oldest_seq?;
    (oldest > cursor.saturating_add(1)).then(|| oldest - cursor - 1)
}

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

async fn swarm_events_stream(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(swarm_id): Path<String>,
    Query(query): Query<SwarmEventsStreamQuery>,
    headers: axum::http::HeaderMap,
) -> Response {
    let repository = crate::workforce::swarm_repository(&state, &principal);
    match repository.get_swarm(&swarm_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "swarm not found"),
        Err(error) => return phoenix_error(error),
    }
    // A reconnect resumes after the last frame it saw instead of replaying
    // the whole journal. The id is bound to this swarm; a cursor from another
    // stream is a client error, never a silent skip. The header is the SSE
    // standard; the query alias serves clients that cannot set headers.
    let header_cursor = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok());
    let resume_after = match header_cursor.or(query.last_event_id.as_deref()) {
        Some(raw) => match parse_swarm_event_cursor(&swarm_id, raw) {
            Some(seq) => seq,
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "Last-Event-ID must be `<swarm_id>:<event seq>` for this swarm",
                )
            }
        },
        None => 0,
    };
    let window = std::time::Duration::from_secs(
        query
            .timeout_seconds
            .unwrap_or(SWARM_EVENT_STREAM_WINDOW_SECONDS)
            .clamp(1, 300),
    );
    let body = async_stream::stream! {
        let poll = std::time::Duration::from_millis(SWARM_EVENT_STREAM_POLL_MS);
        let deadline = tokio::time::Instant::now() + window;
        let mut cursor: i64 = resume_after;
        let mut first_poll = true;
        loop {
            match repository.swarm_events(&swarm_id, SWARM_EVENT_STREAM_REPLAY_LIMIT).await {
                Ok(mut events) => {
                    events.sort_by_key(|event| event.seq);
                    if first_poll {
                        first_poll = false;
                        let oldest = events.first().map(|event| event.seq);
                        if let Some(skipped) = swarm_replay_gap(cursor, events.len(), oldest) {
                            // The bounded replay cannot reach the cursor:
                            // say how much of the journal the client did not
                            // see instead of resuming silently mid-journal.
                            yield Ok::<Event, std::convert::Infallible>(
                                Event::default().event("gap").data(
                                    json!({
                                        "resumed_after": cursor,
                                        "oldest_replayed": oldest,
                                        "skipped": skipped,
                                    })
                                    .to_string(),
                                ),
                            );
                        }
                    }
                    for event in events.iter() {
                        let sequence = event.seq;
                        if sequence <= cursor {
                            continue;
                        }
                        cursor = sequence;
                        yield Ok::<Event, std::convert::Infallible>(
                            Event::default()
                                .id(swarm_event_stream_id(&swarm_id, sequence))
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
                return;
            }
            tokio::time::sleep(poll).await;
        }
    };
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
    let swarms = match state
        .swarms()
        .scoped_to(&owner)
        .list_swarms(None, None, 1000)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return phoenix_error(error),
    };
    let kill_switch = match state.store.kill_switch_active().await {
        Ok(active) => active,
        Err(error) => return phoenix_error(error),
    };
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
    Path((swarm_id, _task_id)): Path<(String, String)>,
) -> Response {
    let swarm = match state.store.get_swarm(&swarm_id).await {
        Ok(Some(swarm)) => swarm,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "swarm not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    };
    if swarm.state != "running" {
        return api_error(
            StatusCode::CONFLICT,
            "the swarm is not running, so no task can be claimed",
        );
    }
    // This parity route historically returned {"claimed":true} without ever
    // writing a lease, so two callers could "claim" the same task and the
    // supervisor never saw it as dispatched. Real claiming is implemented at
    // POST /api/workers/claim; be honest here rather than report a false win.
    api_error(
        StatusCode::NOT_IMPLEMENTED,
        "direct swarm task claiming is not implemented; use POST /api/workers/claim instead",
    )
}

async fn swarm_task_complete(
    State(state): State<AppState>,
    Path((swarm_id, _task_id)): Path<(String, String)>,
) -> Response {
    match state.store.get_swarm(&swarm_id).await {
        Ok(Some(_)) => {}
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "swarm not found"),
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.public_message()),
    }
    // This parity route used to return {"completed":true} without persisting a
    // result or terminal state, so completed work was never recorded and the
    // DAG never advanced. Real completion goes through the worker/task claim
    // flow; do not report a false success.
    api_error(
        StatusCode::NOT_IMPLEMENTED,
        "direct swarm task completion is not implemented; complete the task through the worker claim flow instead",
    )
}

async fn list_subagents(State(state): State<AppState>) -> Response {
    let subagents = match state.managed_subagents().list().await {
        Ok(subagents) => subagents,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    };
    Json(json!({
        "data": subagents.iter().map(subagent_json).collect::<Vec<_>>()
    }))
    .into_response()
}

/// Stores a newly created managed subagent and answers the row that was
/// actually stored.
///
/// The repository is an upsert keyed by owner and name, so a second create for
/// an existing name used to rewrite the stored row: a fresh id, `active` state
/// resurrecting a cancelled or completed worker, and empty checkpoint/result -
/// while `created_at` stayed the old one and the 201 reported values that were
/// never kept. A duplicate create is a conflict; callers update or adopt the
/// existing row instead.
async fn store_new_subagent(state: &AppState, subagent: ManagedSubagentRow) -> Response {
    let repository = state.managed_subagents();
    match repository.get(&subagent.name).await {
        Ok(Some(existing)) => api_error(
            StatusCode::CONFLICT,
            format!(
                "a subagent named `{}` already exists (id {}); update or adopt it instead of re-creating it",
                existing.name, existing.id
            ),
        ),
        Ok(None) => match repository.upsert(&subagent).await {
            Ok(()) => match repository.get(&subagent.name).await {
                Ok(Some(stored)) => {
                    (StatusCode::CREATED, Json(subagent_json(&stored))).into_response()
                }
                Ok(None) => api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the created subagent was not stored",
                ),
                Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
            },
            Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
        },
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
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
        objective: body.objective.clone(),
        bot_name: body.bot_name.clone(),
        parent_run_id: body.parent_run_id.clone(),
        state: "active".into(),
        checkpoint: "{}".into(),
        result: "{}".into(),
        last_heartbeat_at: None,
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    store_new_subagent(&state, subagent).await
}

/// Resolve a subagent reference the way the control routes document it: the
/// canonical `subagent_id` first (that is what the create route returns), then
/// the name alias the name-keyed routes still accept.
async fn resolve_subagent(
    state: &AppState,
    key: &str,
) -> phoenix_core::Result<Option<ManagedSubagentRow>> {
    let repository = state.managed_subagents();
    if let Some(subagent) = repository.get_by_id(key).await? {
        return Ok(Some(subagent));
    }
    repository.get(key).await
}

async fn get_subagent(State(state): State<AppState>, Path(key): Path<String>) -> Response {
    match resolve_subagent(&state, &key).await {
        Ok(Some(subagent)) => Json(subagent_json(&subagent)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// Resolve a managed subagent for a mutating route.
///
/// Same rule as the bot resolver: `Ok(None)` is the only 404. A failed read
/// keeps its own answer instead of claiming the subagent does not exist.
async fn managed_subagent_or_error(
    state: &AppState,
    key: &str,
) -> Result<ManagedSubagentRow, Response> {
    match resolve_subagent(state, key).await {
        Ok(Some(subagent)) => Ok(subagent),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "subagent not found")),
        Err(error) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            error.public_message(),
        )),
    }
}

const SUBAGENT_STATES: &[&str] = &[
    "active",
    "running",
    "cancelled",
    "completed",
    "failed",
    "paused",
];

/// Applies an update request to a stored row, validating every field before
/// changing any of them.
///
/// The handler used to persist role/bot_name first and validate the state
/// afterwards, so a request the server answered with 422 still had its role
/// written. A rejected update now leaves the row untouched.
fn apply_subagent_update(
    subagent: &mut ManagedSubagentRow,
    body: UpdateSubagent,
) -> Result<(), String> {
    if let Some(state) = body
        .state
        .as_deref()
        .filter(|state| !SUBAGENT_STATES.contains(state))
    {
        return Err(format!("unknown subagent state: {state}"));
    }
    if let Some(role) = body.role {
        subagent.role = role;
    }
    if let Some(bot_name) = body.bot_name {
        subagent.bot_name = Some(bot_name);
    }
    if let Some(state) = body.state {
        subagent.state = state;
    }
    Ok(())
}

async fn update_subagent(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<UpdateSubagent>,
) -> Response {
    let mut subagent = match managed_subagent_or_error(&state, &name).await {
        Ok(subagent) => subagent,
        Err(response) => return response,
    };
    if let Err(message) = apply_subagent_update(&mut subagent, body) {
        return api_error(StatusCode::UNPROCESSABLE_ENTITY, &message);
    }
    // One write for every accepted field: state is part of the same row, so a
    // failed write cannot leave the role changed without the state.
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
    }
    Json(subagent_json(&subagent)).into_response()
}

/// Cancels a managed subagent by name.
///
/// This is deliberately not a delete: the managed-subagent repository has no
/// removal operation, and a cancelled row is still the record of the work that
/// was done. The route answers the state it set instead of a 204 that implied
/// the row was gone.
async fn cancel_managed_subagent(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Response {
    managed_subagent_cancel_answer(
        &name,
        state
            .managed_subagents()
            .set_state(&name, "cancelled")
            .await,
    )
}

/// The answer to a managed-subagent cancel.
///
/// `Ok(false)` is the only "not found": the store reached a verdict. A failed
/// write is a server error and keeps its own message.
fn managed_subagent_cancel_answer(name: &str, outcome: phoenix_core::Result<bool>) -> Response {
    match outcome {
        Ok(true) => Json(json!({"id": name, "state": "cancelled"})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

/// The roles the stub planner distributes over the planned helpers.
const PLAN_SUBAGENT_ROLES: &[&str] = &["researcher", "coder", "reviewer"];

/// The only request field the stub planner reads.
const PLAN_SUBAGENT_FIELDS: &[&str] = &["count"];

const PLAN_SUBAGENT_MIN: u64 = 1;
const PLAN_SUBAGENT_MAX: u64 = 20;
const PLAN_SUBAGENT_DEFAULT: u64 = 3;

/// Resolve a plan request against what the stub planner can actually honor.
///
/// It plans a fixed advisory shape and dispatches nothing, so an input it
/// cannot honor (`prompt`, `objective`, `roles`, a budget, a scenario, ...) is
/// refused with the field named - never accepted and silently ignored while
/// the answer looks as if it had been considered.
fn plan_subagents_answer(body: &Value) -> Result<Value, String> {
    if let Some(object) = body.as_object() {
        if let Some(field) = object
            .keys()
            .find(|key| !PLAN_SUBAGENT_FIELDS.contains(&key.as_str()))
        {
            return Err(format!(
                "`{field}` cannot be honored by this planner: it reads only `count` and returns a fixed advisory stub. Send only `count`, or resolve the plan through the swarm/delegation routes."
            ));
        }
    } else {
        return Err("the plan request must be a JSON object".into());
    }
    let count = match body.get("count") {
        None => PLAN_SUBAGENT_DEFAULT,
        Some(value) => match value.as_u64() {
            Some(count) if (PLAN_SUBAGENT_MIN..=PLAN_SUBAGENT_MAX).contains(&count) => count,
            _ => {
                return Err(format!(
                    "`count` must be an integer from {PLAN_SUBAGENT_MIN} to {PLAN_SUBAGENT_MAX}"
                ))
            }
        },
    };
    let roles: Vec<&str> = PLAN_SUBAGENT_ROLES
        .iter()
        .copied()
        .cycle()
        .take(usize::try_from(count).unwrap_or_default())
        .collect();
    Ok(json!({
        "planned": count,
        "spawned": false,
        "roles": roles,
    }))
}

async fn plan_subagents(State(_state): State<AppState>, Json(body): Json<Value>) -> Response {
    match plan_subagents_answer(&body) {
        Ok(answer) => Json(answer).into_response(),
        Err(message) => api_error(StatusCode::BAD_REQUEST, message),
    }
}

async fn subagent_control(State(state): State<AppState>) -> Response {
    let subagents = match state.managed_subagents().list().await {
        Ok(subagents) => subagents,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    };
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
    let mut subagent = match managed_subagent_or_error(&state, name).await {
        Ok(subagent) => subagent,
        Err(response) => return response,
    };
    subagent.state = "active".into();
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
    }
    Json(subagent_json(&subagent)).into_response()
}

async fn promote_subagent(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    let mut subagent = match managed_subagent_or_error(&state, name).await {
        Ok(subagent) => subagent,
        Err(response) => return response,
    };
    subagent.role = body
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or(&subagent.role)
        .to_string();
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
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
        objective: body
            .get("objective")
            .or_else(|| body.get("contract").and_then(|c| c.get("objective")))
            .and_then(Value::as_str)
            .map(str::to_string),
        bot_name: body
            .get("bot_name")
            .and_then(Value::as_str)
            .map(str::to_string),
        parent_run_id: body
            .get("parent_run_id")
            .or_else(|| body.get("parent_agent_id"))
            .and_then(Value::as_str)
            .map(str::to_string),
        state: "active".into(),
        checkpoint: "{}".into(),
        result: "{}".into(),
        last_heartbeat_at: Some(chrono::Utc::now().to_rfc3339()),
        created_at: chrono::Utc::now().to_rfc3339(),
        updated_at: None,
    };
    store_new_subagent(&state, subagent).await
}

async fn cancel_subagent(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
) -> Response {
    let Some(subagent) = (match resolve_subagent(&state, &subagent_id).await {
        Ok(subagent) => subagent,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }) else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    match state
        .managed_subagents()
        .set_state_by_id(&subagent.id, "cancelled")
        .await
    {
        Ok(true) => Json(json!({"id": subagent.id, "state": "cancelled"})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

async fn checkpoint_subagent(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(subagent) = (match resolve_subagent(&state, &subagent_id).await {
        Ok(subagent) => subagent,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }) else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    let checkpoint = body.to_string();
    match state
        .managed_subagents()
        .set_checkpoint_by_id(&subagent.id, &checkpoint)
        .await
    {
        Ok(true) => Json(json!({"id": subagent.id, "checkpointed": true})).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

async fn heartbeat_subagent(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
) -> Response {
    let Some(mut subagent) = (match resolve_subagent(&state, &subagent_id).await {
        Ok(subagent) => subagent,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }) else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    subagent.last_heartbeat_at = Some(chrono::Utc::now().to_rfc3339());
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
    }
    Json(json!({"id": subagent.id, "heartbeat": true})).into_response()
}

async fn replace_subagent(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(mut subagent) = (match resolve_subagent(&state, &subagent_id).await {
        Ok(subagent) => subagent,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }) else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    if let Some(bot_name) = body.get("bot_name").and_then(Value::as_str) {
        subagent.bot_name = Some(bot_name.to_string());
    }
    if let Err(error) = state.managed_subagents().upsert(&subagent).await {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string());
    }
    Json(subagent_json(&subagent)).into_response()
}

/// Decode a stored JSON string back to the value the writer recorded.
///
/// The result/checkpoint columns are strings, so a writer that stored plain
/// text must read back as that text instead of a fabricated null.
fn stored_json(raw: &str) -> Value {
    serde_json::from_str::<Value>(raw).unwrap_or_else(|_| Value::String(raw.to_owned()))
}

async fn subagent_result(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
) -> Response {
    let Some(subagent) = (match resolve_subagent(&state, &subagent_id).await {
        Ok(subagent) => subagent,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }) else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    Json(json!({
        "id": subagent.id,
        "state": subagent.state,
        "result": stored_json(&subagent.result),
    }))
    .into_response()
}

/// Record a managed subagent result: `{"result": <string or JSON value>}`,
/// or a bare string/JSON body.
///
/// The column is a string and the GET route parses it as JSON, so a JSON value
/// is serialized and a string is stored verbatim (a string that is itself JSON
/// reads back as that JSON, which is the documented round trip).
async fn record_subagent_result(
    State(state): State<AppState>,
    Path(subagent_id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    let Some(subagent) = (match resolve_subagent(&state, &subagent_id).await {
        Ok(subagent) => subagent,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }) else {
        return api_error(StatusCode::NOT_FOUND, "subagent not found");
    };
    let stored = match body.get("result") {
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
        None => match &body {
            Value::String(text) => text.clone(),
            value => value.to_string(),
        },
    };
    match state
        .managed_subagents()
        .set_result_by_id(&subagent.id, &stored)
        .await
    {
        Ok(true) => Json(json!({
            "id": subagent.id,
            "recorded": true,
            "result": stored_json(&stored),
        }))
        .into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "subagent not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    }
}

fn parse_list(value: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(value).unwrap_or_default()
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
        // The client contract carries a scheduler-task slot beside each
        // routine. This build creates no scheduler task for a routine - the
        // routine row is the only record and the run/due routes act on it
        // directly - so the slot is answered explicitly rather than omitted:
        // the table reads "no task recorded" instead of "scheduled but never
        // due", and pause/resume (which need a task id) stay hidden.
        "task_id": Value::Null,
        "owner_user_id": Value::Null,
        "task": Value::Null,
        "task_error": Value::Null,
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

/// How long a managed subagent's heartbeat stays evidence of a live worker.
///
/// The stored state is only the last word written; the heartbeat is the one
/// measurement that the worker is still reporting. One window for every
/// reader (API and UI) so they cannot disagree about who is running.
const SUBAGENT_HEARTBEAT_WINDOW_SECONDS: i64 = 300;

/// What a managed subagent row's heartbeat says about the worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubagentLiveness {
    /// A heartbeat inside the window: the worker is reporting.
    Live,
    /// The newest heartbeat is older than the window.
    Stale,
    /// The row claims to run but has no readable heartbeat at all.
    Unknown,
    /// The row is not claiming to run, so liveness is not its question.
    Settled,
}

fn subagent_liveness(
    state_word: &str,
    last_heartbeat_at: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
) -> SubagentLiveness {
    if !matches!(state_word, "active" | "running") {
        return SubagentLiveness::Settled;
    }
    let Some(raw) = last_heartbeat_at else {
        return SubagentLiveness::Unknown;
    };
    let Ok(beat) = chrono::DateTime::parse_from_rfc3339(raw) else {
        return SubagentLiveness::Unknown;
    };
    let age = now.signed_duration_since(beat.with_timezone(&chrono::Utc));
    if age.num_seconds() <= SUBAGENT_HEARTBEAT_WINDOW_SECONDS {
        SubagentLiveness::Live
    } else {
        SubagentLiveness::Stale
    }
}

fn subagent_liveness_label(liveness: SubagentLiveness) -> &'static str {
    match liveness {
        SubagentLiveness::Live => "live",
        SubagentLiveness::Stale => "stale",
        SubagentLiveness::Unknown => "unknown",
        SubagentLiveness::Settled => "settled",
    }
}

fn subagent_json(subagent: &ManagedSubagentRow) -> Value {
    // The frontend reads a nested `contract`, plus `status`/`parent_agent_id`/
    // `subagent_id` mirrors. Emitting only the legacy flat keys made every live
    // row render "Objective not reported by the server" and an unknown status.
    let now = chrono::Utc::now();
    let liveness = subagent_liveness(&subagent.state, subagent.last_heartbeat_at.as_deref(), now);
    let heartbeat_age_seconds = subagent
        .last_heartbeat_at
        .as_deref()
        .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
        .map(|beat| {
            now.signed_duration_since(beat.with_timezone(&chrono::Utc))
                .num_seconds()
        });
    // `running` is a claim about now, so it needs the heartbeat that measures
    // now. A row whose heartbeat is missing or old is reported as stalled:
    // its stored state is history, not evidence that the worker is alive.
    let status = match (subagent.state.as_str(), liveness) {
        ("active" | "running", SubagentLiveness::Live) => "running",
        ("active" | "running", SubagentLiveness::Stale | SubagentLiveness::Unknown) => "stalled",
        (other, _) => other,
    };
    json!({
        "id": subagent.id,
        "subagent_id": subagent.id,
        "name": subagent.name,
        "role": subagent.role,
        "objective": subagent.objective,
        "status": status,
        "parent_agent_id": subagent.parent_run_id,
        "contract": {
            "objective": subagent.objective,
            "role": subagent.role,
            "instructions": Value::Null,
            "timeout_seconds": Value::Null,
        },
        "bot_name": subagent.bot_name,
        "parent_run_id": subagent.parent_run_id,
        "state": subagent.state,
        "checkpoint": serde_json::from_str::<Value>(&subagent.checkpoint).unwrap_or(Value::Null),
        "result": serde_json::from_str::<Value>(&subagent.result).unwrap_or(Value::Null),
        "last_heartbeat_at": subagent.last_heartbeat_at,
        // Freshness is published beside the raw stamp: a client can render
        // "stalled" without re-implementing the window.
        "liveness": subagent_liveness_label(liveness),
        "heartbeat_age_seconds": heartbeat_age_seconds,
        "created_at": subagent.created_at,
    })
}

fn bot_json(bot: &phoenix_storage_surrealdb::BotRow) -> Value {
    phoenix_bot::bot_json(bot)
}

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

/// Resolve a bot by id or name.
///
/// A storage failure is returned as an error, never collapsed into "not
/// found": the screen routes would otherwise report a healthy 404 for a bot
/// that exists but could not be read.
async fn resolve_bot_by_id_or_name(
    state: &AppState,
    bot_id: &str,
) -> phoenix_core::Result<Option<BotRow>> {
    match state.bots().get_bot(bot_id).await {
        Ok(Some(bot)) => Ok(Some(bot)),
        Ok(None) => Ok(state
            .store
            .list_bots(None, None, 500)
            .await?
            .into_iter()
            .find(|bot| bot.name == bot_id)),
        Err(error) => Err(error),
    }
}

/// Decode a persisted takeover state.
///
/// A missing value means "no takeover". A value that cannot be decoded is an
/// error: answering `takeover_active: false` for unreadable state would claim
/// the operator does not hold a screen they may hold.
fn decode_screen_state(
    screen_key: &str,
    raw: Option<String>,
) -> phoenix_core::Result<BotScreenState> {
    let Some(raw) = raw else {
        return Ok(BotScreenState::default());
    };
    serde_json::from_str(&raw).map_err(|error| {
        phoenix_core::PhoenixError::Storage(format!(
            "the screen state `{screen_key}` is unreadable: {error}"
        ))
    })
}

async fn read_screen_state(
    state: &AppState,
    screen_key: &str,
) -> phoenix_core::Result<BotScreenState> {
    decode_screen_state(screen_key, state.store.kv_get(screen_key).await?)
}

async fn write_screen_state(
    state: &AppState,
    screen_key: &str,
    screen: &BotScreenState,
) -> phoenix_core::Result<()> {
    let encoded = serde_json::to_string(screen).map_err(|error| {
        phoenix_core::PhoenixError::Internal(format!(
            "the screen state `{screen_key}` could not be encoded: {error}"
        ))
    })?;
    state.store.kv_set(screen_key, &encoded).await
}

async fn bot_screen_status(State(state): State<AppState>, Path(bot_id): Path<String>) -> Response {
    let bot = match resolve_bot_by_id_or_name(&state, &bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "bot not found"),
        Err(error) => return phoenix_error(error),
    };
    let screen_key = format!("bot.screen.v1:{}", bot.id);
    let mut screen = match read_screen_state(&state, &screen_key).await {
        Ok(screen) => screen,
        Err(error) => return phoenix_error(error),
    };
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
    let bot = match resolve_bot_by_id_or_name(&state, &bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "bot not found"),
        Err(error) => return phoenix_error(error),
    };
    let screen_key = format!("bot.screen.v1:{}", bot.id);
    let mut screen = match read_screen_state(&state, &screen_key).await {
        Ok(screen) => screen,
        Err(error) => return phoenix_error(error),
    };
    // Stop the bot before recording the takeover: a takeover marked active
    // while the pause failed would claim a control the operator does not have.
    let paused = match state
        .bots()
        .pause_bot(&bot.id, "human screen takeover", "operator")
        .await
    {
        Ok(bot) => bot,
        Err(error) => return phoenix_error(error),
    };
    screen.takeover_active = true;
    screen.takeover_by = Some(principal.id.to_string());
    screen.takeover_at = Some(chrono::Utc::now().to_rfc3339());
    if let Err(error) = write_screen_state(&state, &screen_key, &screen).await {
        return phoenix_error(error);
    }
    Json(json!({
        "bot_id": bot.id,
        "bot_name": bot.name,
        "takeover_active": true,
        "takeover_at": screen.takeover_at,
        "bot_state": paused.state,
    }))
    .into_response()
}

async fn bot_screen_handback(
    State(state): State<AppState>,
    Path(bot_id): Path<String>,
) -> Response {
    let bot = match resolve_bot_by_id_or_name(&state, &bot_id).await {
        Ok(Some(bot)) => bot,
        Ok(None) => return api_error(StatusCode::NOT_FOUND, "bot not found"),
        Err(error) => return phoenix_error(error),
    };
    let screen_key = format!("bot.screen.v1:{}", bot.id);
    let mut screen = match read_screen_state(&state, &screen_key).await {
        Ok(screen) => screen,
        Err(error) => return phoenix_error(error),
    };
    // Resume before clearing the takeover: if the bot cannot be handed back,
    // the operator still holds the screen and can retry, instead of being told
    // the handback happened while the bot stayed paused.
    let resumed = match state.bots().resume_bot(&bot.id, "operator").await {
        Ok(bot) => bot,
        Err(error) => return phoenix_error(error),
    };
    screen.takeover_active = false;
    if let Err(error) = write_screen_state(&state, &screen_key, &screen).await {
        return phoenix_error(error);
    }
    Json(json!({
        "bot_id": bot.id,
        "bot_name": bot.name,
        "takeover_active": false,
        "bot_state": resumed.state,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
struct DistillSkillRequest {
    skill_name: String,
    description: String,
    #[serde(default)]
    steps: Vec<String>,
    #[serde(default)]
    evidence: Option<String>,
}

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
    principal: Principal,
    Path(bot_id): Path<String>,
    Json(body): Json<DistillSkillRequest>,
) -> Response {
    let bot = match bot_for_owner(&state, &bot_id, &principal).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let workspace = match bot_workspace(&state, &bot) {
        Ok(workspace) => workspace,
        Err(response) => return response,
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
    // The workshop proposal lands in this bot's own workspace, never in a
    // shared queue: another bot must not see what this one drafted.
    let reason = format!("distilled in the `{}` bot workshop", bot.name);
    let staged = match workspace.stage(&name, &content, &reason) {
        Ok(staged) => staged,
        Err(error) => return library_error_response(error),
    };
    (
        StatusCode::CREATED,
        Json(json!({
            "proposal": {
                "id": staged.id,
                "bot_id": bot.id,
                "bot_name": bot.name,
                "skill_name": staged.name,
                "state": "pending_review",
                "workspace": workspace.root().display().to_string(),
                "reason": staged.reason,
                "created_at": staged.created_at,
            },
            "requires_review": true,
        })),
    )
        .into_response()
}

fn bot_skills_workspace_root(state: &AppState) -> Option<&std::path::Path> {
    state
        .config
        .security
        .workspace_roots
        .first()
        .map(std::path::PathBuf::as_path)
}

/// Resolve a bot reference (id or name) inside the caller's owner scope.
async fn bot_for_owner(
    state: &AppState,
    reference: &str,
    principal: &Principal,
) -> Result<BotRow, Response> {
    let owner = memory_owner_for_principal(principal);
    let bots = state.bots().scoped_to(&owner);
    if let Some(bot) = bots.get_bot(reference).await.map_err(phoenix_error)? {
        return Ok(bot);
    }
    match bots.get_bot_by_name(reference).await {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err(api_error(StatusCode::NOT_FOUND, "bot not found")),
        Err(error) => Err(phoenix_error(error)),
    }
}

fn bot_workspace(state: &AppState, bot: &BotRow) -> Result<BotSkillWorkspace, Response> {
    BotSkillWorkspace::resolve(bot_skills_workspace_root(state), &bot.id).map_err(|error| {
        api_error(
            StatusCode::BAD_REQUEST,
            format!(
                "the skills workspace for bot `{}` cannot be resolved: {error}",
                bot.name
            ),
        )
    })
}

fn bot_skill_selection(bot: &BotRow) -> Option<Vec<String>> {
    phoenix_bot::allowed_skills(&phoenix_bot::profile_from_row(bot))
}

fn authored_skill_json(skill: &AuthoredSkill) -> Value {
    json!({
        "name": skill.name,
        "state": skill.state.as_str(),
        "description": skill.description,
        "path": skill.path,
    })
}

fn selected_skill_json(
    name: &str,
    catalog: &[phoenix_skills::Skill],
    installed: &[phoenix_storage_surrealdb::records::skills::SkillRow],
) -> Value {
    let discovered = catalog
        .iter()
        .find(|skill| skill.name.eq_ignore_ascii_case(name));
    let row = installed
        .iter()
        .find(|row| row.name.eq_ignore_ascii_case(name));
    let (skill_state, description, path) = match (discovered, row) {
        (Some(skill), _) => (
            "enabled",
            skill.description.clone(),
            Some(skill.path.display().to_string()),
        ),
        // An installed row whose directory is gone is missing, never enabled:
        // the catalogue cannot hand out a body that is not on disk.
        (None, Some(row)) => (
            if row.enabled { "missing" } else { "disabled" },
            row.description.clone().unwrap_or_default(),
            row.path.clone(),
        ),
        (None, None) => ("missing", String::new(), None),
    };
    json!({
        "name": name,
        "state": skill_state,
        "description": description,
        "path": path,
        "installed": row.is_some(),
        "catalog_enabled": row.map(|row| row.enabled),
    })
}

fn library_error_response(error: phoenix_skills::LibraryError) -> Response {
    use phoenix_skills::LibraryError;
    let detail = error.to_string();
    let status = match error {
        LibraryError::NotFound(_) | LibraryError::ArchiveNotFound(_) => StatusCode::NOT_FOUND,
        LibraryError::AlreadyExists(_) | LibraryError::Pinned(_) | LibraryError::StaleVersion => {
            StatusCode::CONFLICT
        }
        LibraryError::InvalidName | LibraryError::InvalidContent(_) | LibraryError::State(_) => {
            StatusCode::BAD_REQUEST
        }
        LibraryError::NotAgentManaged(_) | LibraryError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    api_error(status, &detail)
}

async fn patch_bot_skills(
    state: &AppState,
    principal: &Principal,
    bot_id: &str,
    skills: Vec<String>,
) -> Result<(), Response> {
    let owner = memory_owner_for_principal(principal);
    state
        .bots()
        .scoped_to(&owner)
        .patch_bot(
            bot_id,
            phoenix_storage_surrealdb::BotPatch {
                skills: Some(skills),
                ..Default::default()
            },
            &owner,
        )
        .await
        .map(|_| ())
        .map_err(phoenix_error)
}

/// `GET /api/bots/{bot}/skills` - the two sections the bot detail Skills tab
/// renders: catalog skills the bot selected, and skills the bot authored in
/// its own workspace, each with an honest state.
async fn bot_skills(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_id): Path<String>,
) -> Response {
    let bot = match bot_for_owner(&state, &bot_id, &principal).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let workspace = match bot_workspace(&state, &bot) {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let selection = bot_skill_selection(&bot);
    let authored = match workspace.list_authored(selection.as_deref()) {
        Ok(entries) => entries,
        Err(error) => return library_error_response(error),
    };
    let pending = match workspace.library().pending() {
        Ok(entries) => entries,
        Err(error) => return library_error_response(error),
    };
    // The skill repository is paginated; drain it in bounded pages so a
    // catalog larger than one page is never silently truncated.
    const SKILL_PAGE: usize = 500;
    let mut installed = Vec::new();
    let mut offset = 0;
    loop {
        match state.skills().list_skills(SKILL_PAGE, offset).await {
            Ok(page) if page.len() == SKILL_PAGE => {
                installed.extend(page);
                offset += SKILL_PAGE;
            }
            Ok(page) => {
                installed.extend(page);
                break;
            }
            Err(error) => return phoenix_error(error),
        }
    }
    let catalog = phoenix_skills::discover_all(&phoenix_skills::default_skill_dirs(
        bot_skills_workspace_root(&state),
    ));
    // A skill owned by the authored section is not repeated as a catalog
    // selection; the UI renders it once, under its true owner.
    let authored_names: std::collections::BTreeSet<String> = authored
        .iter()
        .map(|entry| entry.name.to_ascii_lowercase())
        .collect();
    let selected = selection.as_ref().map(|names| {
        names
            .iter()
            .filter(|name| !authored_names.contains(&name.to_ascii_lowercase()))
            .map(|name| selected_skill_json(name, &catalog, &installed))
            .collect::<Vec<_>>()
    });
    Json(json!({
        "bot_id": bot.id,
        "bot": bot.name,
        "workspace": workspace.root().display().to_string(),
        "unrestricted": selection.is_none(),
        "selected": selected,
        "authored": authored.iter().map(authored_skill_json).collect::<Vec<_>>(),
        "pending": pending
            .iter()
            .map(|entry| json!({
                "id": entry.id,
                "action": entry.action,
                "name": entry.name,
                "reason": entry.reason,
                "created_at": entry.created_at,
            }))
            .collect::<Vec<_>>(),
    }))
    .into_response()
}

async fn enable_authored_skill(
    State(state): State<AppState>,
    principal: Principal,
    Path((bot_id, skill_name)): Path<(String, String)>,
) -> Response {
    let bot = match bot_for_owner(&state, &bot_id, &principal).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let workspace = match bot_workspace(&state, &bot) {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let Some(skill) = workspace.find(&skill_name) else {
        return api_error(
            StatusCode::NOT_FOUND,
            format!(
                "authored skill `{skill_name}` is missing on disk; a missing skill cannot be enabled"
            ),
        );
    };
    let Some(mut selection) = bot_skill_selection(&bot) else {
        return Json(json!({
            "bot_id": bot.id,
            "skill": skill.name,
            "enabled": true,
            "unrestricted": true,
            "note": "the bot is unrestricted; every authored skill is already loadable",
        }))
        .into_response();
    };
    if !selection
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&skill.name))
    {
        selection.push(skill.name.clone());
        selection.sort();
        selection.dedup();
        if let Err(response) =
            patch_bot_skills(&state, &principal, &bot.id, selection.clone()).await
        {
            return response;
        }
    }
    Json(json!({
        "bot_id": bot.id,
        "skill": skill.name,
        "enabled": true,
        "selection": selection,
    }))
    .into_response()
}

async fn disable_authored_skill(
    State(state): State<AppState>,
    principal: Principal,
    Path((bot_id, skill_name)): Path<(String, String)>,
) -> Response {
    let bot = match bot_for_owner(&state, &bot_id, &principal).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let workspace = match bot_workspace(&state, &bot) {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let resolved = match workspace.resolve_name(&skill_name) {
        Ok(Some(name)) => name,
        Ok(None) => {
            return api_error(
                StatusCode::NOT_FOUND,
                format!("authored skill `{skill_name}` not found"),
            )
        }
        Err(error) => return library_error_response(error),
    };
    let Some(selection) = bot_skill_selection(&bot) else {
        return api_error(
            StatusCode::CONFLICT,
            "the bot is unrestricted; its skill selection is not a list to disable from",
        );
    };
    let filtered: Vec<String> = selection
        .iter()
        .filter(|name| !name.eq_ignore_ascii_case(&resolved))
        .cloned()
        .collect();
    if filtered != selection {
        if let Err(response) = patch_bot_skills(&state, &principal, &bot.id, filtered.clone()).await
        {
            return response;
        }
    }
    Json(json!({
        "bot_id": bot.id,
        "skill": resolved,
        "enabled": false,
        "selection": filtered,
    }))
    .into_response()
}

async fn remove_authored_skill(
    State(state): State<AppState>,
    principal: Principal,
    Path((bot_id, skill_name)): Path<(String, String)>,
) -> Response {
    let bot = match bot_for_owner(&state, &bot_id, &principal).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let workspace = match bot_workspace(&state, &bot) {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    let Some(skill) = workspace.find(&skill_name) else {
        return api_error(
            StatusCode::NOT_FOUND,
            format!(
                "authored skill `{skill_name}` is missing on disk; disable it to drop it from the selection"
            ),
        );
    };
    let archived = match workspace.archive(&skill.name) {
        Ok(archived) => archived,
        Err(error) => return library_error_response(error),
    };
    if let Some(selection) = bot_skill_selection(&bot) {
        let filtered: Vec<String> = selection
            .iter()
            .filter(|name| !name.eq_ignore_ascii_case(&skill.name))
            .cloned()
            .collect();
        if filtered != selection {
            // The failure is still a response: the archive above succeeded, so
            // the error must say the selection entry could not be removed.
            if patch_bot_skills(&state, &principal, &bot.id, filtered.clone())
                .await
                .is_err()
            {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!(
                        "the authored skill was archived ({archived}) but its selection entry could not be removed"
                    ),
                );
            }
        }
    }
    Json(json!({
        "bot_id": bot.id,
        "skill": skill.name,
        "removed": true,
        "archived": archived,
    }))
    .into_response()
}

async fn approve_authored_skill(
    State(state): State<AppState>,
    principal: Principal,
    Path((bot_id, proposal_id)): Path<(String, String)>,
) -> Response {
    let bot = match bot_for_owner(&state, &bot_id, &principal).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let workspace = match bot_workspace(&state, &bot) {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    match workspace.approve(&proposal_id) {
        Ok(skill) => Json(json!({
            "bot_id": bot.id,
            "proposal_id": proposal_id,
            "approved": true,
            "name": skill.name,
            "enabled": false,
            "note": "enable it to add it to the bot's selection",
        }))
        .into_response(),
        Err(error) => library_error_response(error),
    }
}

async fn reject_authored_skill(
    State(state): State<AppState>,
    principal: Principal,
    Path((bot_id, proposal_id)): Path<(String, String)>,
) -> Response {
    let bot = match bot_for_owner(&state, &bot_id, &principal).await {
        Ok(bot) => bot,
        Err(response) => return response,
    };
    let workspace = match bot_workspace(&state, &bot) {
        Ok(workspace) => workspace,
        Err(response) => return response,
    };
    match workspace.reject(&proposal_id) {
        Ok(()) => Json(json!({
            "bot_id": bot.id,
            "proposal_id": proposal_id,
            "rejected": true,
        }))
        .into_response(),
        Err(error) => library_error_response(error),
    }
}

#[cfg(test)]
mod hermes_parity_tests {
    use super::*;

    #[test]
    fn recovery_offers_discard_for_never_started_swarms_but_not_live_ones() {
        // No swarm yet: the partial create can be registered or discarded.
        assert_eq!(
            swarm_recovery_actions("planning", &[]),
            Some(vec!["register", "discard"])
        );
        // A never-started swarm is residue: discard is the only honest action.
        assert_eq!(
            swarm_recovery_actions("planning", &["planning".to_owned()]),
            Some(vec!["discard"])
        );
        // A terminal swarm does not own live work either.
        assert_eq!(
            swarm_recovery_actions("planning", &["cancelled".to_owned()]),
            Some(vec!["discard"])
        );
        // Live work owns the graph: recovery must stay out of it.
        for live in ["running", "paused", "aggregating"] {
            assert_eq!(
                swarm_recovery_actions("planning", &[live.to_owned()]),
                None,
                "{live} must not be discardable"
            );
        }
        // An unreadable state is not silently treated as residue.
        assert_eq!(
            swarm_recovery_actions("planning", &["not-a-state".to_owned()]),
            None
        );
        // Only planning goals are recovery candidates.
        assert_eq!(swarm_recovery_actions("active", &[]), None);
        assert_eq!(swarm_recovery_actions("cancelled", &[]), None);
    }

    #[test]
    fn an_unreadable_screen_state_is_an_error_not_a_default() {
        let missing =
            decode_screen_state("bot.screen.v1:b", None).expect("a missing state is no takeover");
        assert!(!missing.takeover_active);

        let stored = decode_screen_state(
            "bot.screen.v1:b",
            Some(r#"{"takeover_active":true,"takeover_by":"operator"}"#.into()),
        )
        .expect("a stored state decodes");
        assert!(stored.takeover_active);
        assert_eq!(stored.takeover_by.as_deref(), Some("operator"));

        let error = decode_screen_state("bot.screen.v1:b", Some("{not json".into()))
            .expect_err("an unreadable state must not become the default");
        assert!(
            error.to_string().contains("bot.screen.v1:b"),
            "the error names the unreadable state: {error}"
        );
    }

    #[test]
    fn a_swarm_resume_cursor_is_bound_to_its_swarm() {
        assert_eq!(parse_swarm_event_cursor("swm_a", "swm_a:7"), Some(7));
        assert_eq!(parse_swarm_event_cursor("swm_a", "swm_b:7"), None);
        assert_eq!(parse_swarm_event_cursor("swm_a", "7"), None);
        assert_eq!(parse_swarm_event_cursor("swm_a", "swm_a:-1"), None);
        assert_eq!(parse_swarm_event_cursor("swm_a", "swm_a:not-a-seq"), None);
        assert_eq!(swarm_event_stream_id("swm_a", 7), "swm_a:7");
    }

    #[test]
    fn the_resume_cursor_query_alias_is_accepted() {
        // EventSource cannot set headers, so the cursor is also a query field.
        let aliased: SwarmEventsStreamQuery =
            serde_json::from_value(json!({"lastEventId": "swm_a:7"})).expect("camelCase alias");
        assert_eq!(aliased.last_event_id.as_deref(), Some("swm_a:7"));
        let canonical: SwarmEventsStreamQuery =
            serde_json::from_value(json!({"last_event_id": "swm_a:8"})).expect("canonical name");
        assert_eq!(canonical.last_event_id.as_deref(), Some("swm_a:8"));
        let none: SwarmEventsStreamQuery =
            serde_json::from_value(json!({})).expect("an absent cursor is no cursor");
        assert_eq!(none.last_event_id, None);
    }

    #[test]
    fn a_replay_that_cannot_reach_the_cursor_is_labelled() {
        // A short journal reaches any cursor: nothing was skipped.
        assert_eq!(swarm_replay_gap(3, 2, Some(4)), None);
        // A full window that starts right after the cursor is a complete replay.
        assert_eq!(
            swarm_replay_gap(10, SWARM_EVENT_STREAM_REPLAY_LIMIT, Some(11)),
            None
        );
        // A full window that starts later has dropped the events between:
        // name how many instead of silently resuming mid-journal.
        assert_eq!(
            swarm_replay_gap(10, SWARM_EVENT_STREAM_REPLAY_LIMIT, Some(600)),
            Some(589)
        );
        // A first connection (cursor 0) over a full window is a gap too.
        assert_eq!(
            swarm_replay_gap(0, SWARM_EVENT_STREAM_REPLAY_LIMIT, Some(2)),
            Some(1)
        );
        // No events at all: nothing to label.
        assert_eq!(swarm_replay_gap(10, 0, None), None);
    }

    #[test]
    fn the_plan_route_refuses_inputs_it_cannot_honor() {
        let honored = plan_subagents_answer(&json!({"count": 2}))
            .expect("count is the one input this planner reads");
        assert_eq!(honored["planned"], json!(2));
        assert_eq!(
            honored["roles"].as_array().map(Vec::len),
            Some(2),
            "the role list matches the planned count: {honored}"
        );
        assert_eq!(honored["spawned"], json!(false));
        let default = plan_subagents_answer(&json!({})).expect("an empty body plans the default");
        assert_eq!(default["planned"], json!(3));
        for field in [
            "prompt",
            "objective",
            "roles",
            "budget",
            "scenario",
            "delegation_enabled",
        ] {
            let mut body = serde_json::Map::new();
            body.insert(field.to_owned(), json!("x"));
            let error = plan_subagents_answer(&Value::Object(body))
                .expect_err("an input the stub cannot honor is refused");
            assert!(error.contains(field), "the refusal names {field}: {error}");
        }
        let bad_count = plan_subagents_answer(&json!({"count": "four"}))
            .expect_err("a malformed count is refused, not defaulted");
        assert!(bad_count.contains("count"), "{bad_count}");
        let out_of_range = plan_subagents_answer(&json!({"count": 21}))
            .expect_err("an out-of-range count is refused, not clamped");
        assert!(out_of_range.contains("count"), "{out_of_range}");
    }

    #[test]
    fn distilled_skill_markdown_has_valid_frontmatter_and_steps() {
        let md = format_distilled_skill_md(
            "triage-prs",
            "Triage open pull requests",
            &["Fetch open PRs".into(), "Label by risk".into()],
            Some("run-123 passed"),
        );
        assert!(
            md.starts_with("---\nname: triage-prs\ndescription: Triage open pull requests\n---\n")
        );
        assert!(md.contains("1. Fetch open PRs"));
        assert!(md.contains("2. Label by risk"));
        assert!(md.contains("run-123 passed"));
    }
}

#[cfg(test)]
mod canonical_thread_tests {
    use super::*;

    #[test]
    fn a_bots_canonical_thread_id_is_stable_and_bot_specific() {
        let first = canonical_bot_thread_id("bot_alpha");
        // The id is derived, not minted: a restart resolves the same thread.
        assert_eq!(first, canonical_bot_thread_id("bot_alpha"));
        assert_ne!(first, canonical_bot_thread_id("bot_beta"));
        // It is a normal thread id the storage and routes accept.
        assert_eq!(first.to_string().parse::<ThreadId>().ok(), Some(first));
    }
}

#[cfg(test)]
mod model_config_validation_tests {
    use super::*;

    fn codes(issues: &[Value]) -> Vec<&str> {
        issues
            .iter()
            .filter_map(|issue| issue["code"].as_str())
            .collect()
    }

    #[test]
    fn capability_scope_patches_only_the_fields_the_request_declares() {
        let capabilities_only: Capabilities =
            serde_json::from_value(json!({"capabilities": ["read"]}))
                .expect("a capabilities-only body deserializes");
        // Absent is not empty: an undeclared field must stay unpatched.
        assert_eq!(capabilities_only.toolsets, None);
        assert_eq!(capabilities_only.skills, None);

        let declared: Capabilities = serde_json::from_value(
            json!({"capabilities": ["read"], "toolsets": ["filesystem"], "skills": []}),
        )
        .expect("a fully declared body deserializes");
        assert_eq!(declared.toolsets, Some(vec!["filesystem".to_string()]));
        // An explicit empty list is a declaration and must still be patched.
        assert_eq!(declared.skills, Some(Vec::new()));
    }

    #[test]
    fn unknown_models_unknown_fields_and_credential_shaped_sampling_are_issues() {
        let issues = model_config_issues(
            &json!({
                "primary": "not-a-model",
                "mystery": true,
                "sampling": {"api_key": "sk-live", "max_tokens": 256, "temperature": 0.2}
            }),
            &["fast-model".to_string()],
        );
        let codes = codes(&issues);
        assert!(codes.contains(&"unknown_model"), "issues: {issues:?}");
        assert!(codes.contains(&"unknown_field"), "issues: {issues:?}");
        assert!(
            codes.contains(&"credential_shaped_key"),
            "issues: {issues:?}"
        );
        // A legitimate sampling knob is not mistaken for a credential.
        assert!(
            !issues
                .iter()
                .any(|issue| issue["field"] == json!("sampling.max_tokens")),
            "issues: {issues:?}"
        );
    }

    #[test]
    fn a_well_formed_configuration_has_no_issues() {
        let issues = model_config_issues(
            &json!({
                "primary": "fast-model",
                "fallbacks": ["fast-model"],
                "sampling": {"temperature": 0.2},
                "counsel": {"enabled": true, "members": ["fast-model"], "rounds": 2, "quorum": 1},
                "mixture": {
                    "enabled": false,
                    "references": ["fast-model"],
                    "strategy": "sequential",
                    "max_workers": 2
                }
            }),
            &["fast-model".to_string()],
        );
        assert!(issues.is_empty(), "unexpected issues: {issues:?}");
    }

    fn stored_row(name: &str, params: &str) -> BotModelConfigRow {
        BotModelConfigRow {
            bot_name: name.to_owned(),
            model: "fast-model".to_owned(),
            provider: None,
            params: params.to_owned(),
            updated_at: "2026-12-17T00:00:00Z".to_owned(),
        }
    }

    /// V-28: a save and a read must use one key order (id first, like the
    /// inbox). A legacy row under either key must not shadow the save.
    #[tokio::test]
    async fn a_saved_model_config_is_not_shadowed_by_a_legacy_row() {
        for legacy_key in ["bot-1", "alpha"] {
            let mut rows: std::collections::HashMap<String, BotModelConfigRow> =
                std::collections::HashMap::new();
            rows.insert(
                legacy_key.to_owned(),
                stored_row(legacy_key, r#"{"primary":"legacy"}"#),
            );
            let saved = model_config_row(
                "bot-1",
                "alpha",
                "fast-model".to_owned(),
                r#"{"primary":"new"}"#.to_owned(),
                "2026-12-17T00:00:00Z".to_owned(),
            );
            rows.insert(saved.bot_name.clone(), saved);
            let [by_id, by_name] = model_config_keys("bot-1", "alpha");
            let read = stored_model_config(
                Ok(rows.get(by_id).cloned()),
                std::future::ready(Ok(rows.get(by_name).cloned())),
            )
            .await
            .expect("the read resolves")
            .expect("a row is stored");
            assert_eq!(
                read.params, r#"{"primary":"new"}"#,
                "the legacy row under `{legacy_key}` shadowed the save"
            );
        }
    }

    #[tokio::test]
    async fn a_failed_stored_config_read_is_an_error_not_an_empty_block() {
        let id_failed = stored_model_config(
            Err(phoenix_core::PhoenixError::Storage("down".into())),
            std::future::ready(Ok(Some(stored_row("by-name", "{}")))),
        )
        .await;
        assert!(
            id_failed.is_err(),
            "a failed id read must not fall back silently"
        );

        let name_failed = stored_model_config(
            Ok(None),
            std::future::ready(Err(phoenix_core::PhoenixError::Storage("down".into()))),
        )
        .await;
        assert!(
            name_failed.is_err(),
            "a failed name read is not an absent block"
        );

        let id_first = stored_model_config(
            Ok(Some(stored_row("by-id", "{}"))),
            std::future::ready(Ok(Some(stored_row("by-name", "{}")))),
        )
        .await
        .expect("a stored id read resolves")
        .expect("the id row is present");
        assert_eq!(id_first.bot_name, "by-id");

        let by_name = stored_model_config(
            Ok(None),
            std::future::ready(Ok(Some(stored_row("by-name", "{}")))),
        )
        .await
        .expect("the name fallback read resolves")
        .expect("the name row is present");
        assert_eq!(by_name.bot_name, "by-name");
    }

    /// LOG-6 pin: `cleared: true` may only follow two successful deletes. A
    /// discarded delete error would tell the operator the old block is gone
    /// while it still steers the bot.
    #[tokio::test]
    async fn a_failed_model_config_delete_is_answered_not_discarded() {
        let id_failed = clear_model_config_keys(
            Err(phoenix_core::PhoenixError::Storage("down".into())),
            std::future::ready(Ok(true)),
        )
        .await;
        assert!(
            id_failed.is_err(),
            "a failed id delete must not read as cleared"
        );

        let name_failed = clear_model_config_keys(
            Ok(true),
            std::future::ready(Err(phoenix_core::PhoenixError::Storage("down".into()))),
        )
        .await;
        assert!(
            name_failed.is_err(),
            "a failed name delete must not read as cleared"
        );

        clear_model_config_keys(Ok(true), std::future::ready(Ok(false)))
            .await
            .expect("both deletes succeeded");
    }

    #[test]
    fn an_unreadable_stored_block_is_an_error_not_an_empty_config() {
        let corrupt = stored_model_config_json(Some(stored_row("alpha", "{not json")));
        assert!(
            corrupt.is_err(),
            "a corrupt block must not read as an empty config"
        );

        let decoded = stored_model_config_json(Some(stored_row("alpha", r#"{"primary":"m"}"#)))
            .expect("a valid block decodes");
        assert_eq!(decoded["primary"], json!("m"));

        let absent = stored_model_config_json(None).expect("no row is an empty block");
        assert_eq!(absent, json!({}));
    }

    #[test]
    fn counsel_and_mixture_limits_are_enforced() {
        let known: Vec<String> = (0..6).map(|index| format!("model-{index}")).collect();
        let issues = model_config_issues(
            &json!({
                "counsel": {"members": known, "rounds": 9, "quorum": 6},
                "mixture": {"references": known, "strategy": "round-robin", "max_workers": 9}
            }),
            &known,
        );
        let codes = codes(&issues);
        for expected in [
            "too_many_counsel_members",
            "invalid_counsel_rounds",
            "invalid_counsel_quorum",
            "too_many_mixture_references",
            "invalid_mixture_strategy",
            "invalid_mixture_workers",
        ] {
            assert!(codes.contains(&expected), "{expected} missing: {issues:?}");
        }
    }

    fn catalog() -> phoenix_config::Config {
        let mut config = phoenix_config::Config::default();
        config.models.push(phoenix_config::ModelConfig {
            id: "fast-model".into(),
            provider: "mock".into(),
            aliases: vec!["fast".into()],
            fallbacks: vec!["backup-model".into()],
            ..Default::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "backup-model".into(),
            provider: "mock".into(),
            ..Default::default()
        });
        config
    }

    fn plan(config: Value, bot_model: Option<&str>) -> Value {
        resolve_model_config_envelope("alpha", bot_model, config, &catalog())["resolved"]["plan"]
            .clone()
    }

    /// One precedence ladder for the preview and for dispatch: an explicit
    /// primary wins, `inherit` and blank are not models, and a bot model is
    /// trimmed. `ResolvedBotModel` is the owner of that rule.
    #[test]
    fn the_previewed_primary_follows_the_shared_precedence() {
        let cases = [
            (
                json!({"primary": "fast-model"}),
                Some("bot-model"),
                json!("fast-model"),
                "bot.model_config",
            ),
            (
                json!({"primary": " inherit "}),
                Some("bot-model"),
                json!("bot-model"),
                "bot.model",
            ),
            (
                json!({"primary": "   "}),
                Some("bot-model"),
                json!("bot-model"),
                "bot.model",
            ),
            (
                json!({}),
                Some(" bot-model "),
                json!("bot-model"),
                "bot.model",
            ),
            (json!({}), Some("inherit"), Value::Null, "default"),
            (json!({}), Some("  "), Value::Null, "default"),
            (json!({}), None, Value::Null, "default"),
        ];
        for (config, bot_model, primary, source) in cases {
            let resolved = plan(config, bot_model);
            assert_eq!(resolved["primary"], primary, "expected source {source}");
            assert_eq!(resolved["primary_source"], json!(source));
        }
    }

    /// The previewed fallback chain is the one the router would use: the
    /// primary model's configured chain when the bot block declares none.
    #[test]
    fn the_previewed_fallback_chain_names_its_real_source() {
        let inherited = plan(json!({}), Some("fast"));
        assert_eq!(inherited["fallbacks"], json!(["backup-model"]));
        assert_eq!(inherited["fallbacks_source"], json!("primary_model"));

        let declared = plan(json!({"fallbacks": [" fast-model ", ""]}), None);
        assert_eq!(declared["fallbacks"], json!(["fast-model"]));
        assert_eq!(declared["fallbacks_source"], json!("bot.model_config"));

        let unresolved = plan(json!({}), Some("not-configured"));
        assert_eq!(unresolved["fallbacks"], json!([]));
        assert_eq!(unresolved["fallbacks_source"], json!("primary_model"));
    }
}

#[cfg(test)]
mod bot_surface_honesty_tests {
    use super::*;

    fn bot(id: &str, name: &str) -> BotRow {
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
            paused_reason: None,
            paused_at: None,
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

    fn event(entity_id: &str, actor: Option<&str>, kind: &str) -> WorkforceEventRow {
        WorkforceEventRow {
            id: format!("evt-{entity_id}-{kind}"),
            entity_kind: "bot".to_owned(),
            entity_id: entity_id.to_owned(),
            seq: 1,
            kind: kind.to_owned(),
            from_state: None,
            to_state: None,
            actor: actor.map(str::to_owned),
            message: None,
            payload: "{}".to_owned(),
            created_at: "2026-12-17T00:00:00Z".to_owned(),
        }
    }

    fn routine() -> BotRoutineRow {
        BotRoutineRow {
            id: "brtn_1".to_owned(),
            bot_name: "alpha".to_owned(),
            name: "standup".to_owned(),
            steps: "[\"report\"]".to_owned(),
            trigger: "{\"schedule_type\":\"interval\",\"spec\":{\"every_seconds\":60}}".to_owned(),
            state: "active".to_owned(),
            runs: 0,
            created_at: "2026-12-17T00:00:00Z".to_owned(),
            updated_at: None,
        }
    }

    #[test]
    fn a_chat_message_exposes_the_sender_and_readable_body() {
        let row = MessageRow {
            id: "msg-1".to_owned(),
            thread_id: "thread-1".to_owned(),
            role: "assistant".to_owned(),
            parts: json!([
                {"type": "text", "text": "first"},
                {"type": "tool_call"}
            ])
            .to_string(),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: "2026-12-17T00:00:00Z".to_owned(),
            run_id: None,
        };
        let value = chat_message_json(row);
        assert_eq!(value["sender"], json!("assistant"));
        // Text is joined and a non-text part is named, never silently dropped.
        assert_eq!(value["body"], json!("first\n[tool_call]"));
        assert_eq!(value["created_at"], json!("2026-12-17T00:00:00Z"));
        assert_eq!(value["role"], json!("assistant"));
    }

    #[test]
    fn a_routine_answer_carries_an_explicit_empty_task_slot() {
        let value = routine_json(&routine());
        for key in ["task", "task_id", "owner_user_id", "task_error"] {
            assert!(value.get(key).is_some(), "{key} must be explicit");
            assert_eq!(value[key], Value::Null, "{key} must be null");
        }
        let deleted = routine_deletion_json("standup");
        assert_eq!(deleted["routine"], json!("standup"));
        assert_eq!(deleted["removed"], json!(true));
        // No scheduler task exists, so none may be claimed retired.
        assert_eq!(deleted["task_deletion"], json!("no_task_recorded"));
    }

    fn routine_with(trigger: &str, last: &str) -> BotRoutineRow {
        BotRoutineRow {
            trigger: trigger.to_owned(),
            created_at: last.to_owned(),
            updated_at: Some(last.to_owned()),
            ..routine()
        }
    }

    fn at(text: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(text)
            .expect("a valid timestamp")
            .with_timezone(&chrono::Utc)
    }

    /// V-29: a failed routine read is an error status with context, never an
    /// empty 200 list that claims the bot has no routines.
    #[test]
    fn a_failed_routine_read_is_an_error_not_an_empty_list() {
        let failed = routine_read_answer(
            "alpha",
            Err(phoenix_core::PhoenixError::Storage("down".into())),
        );
        match failed {
            Ok(rows) => panic!("a failed read answered {} routine(s)", rows.len()),
            Err(response) => assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR),
        }

        let rows = routine_read_answer("alpha", Ok(vec![routine()]))
            .expect("a successful read answers the rows");
        assert_eq!(rows.len(), 1);
    }

    /// V-30: id- and name-addressed routes resolve to the same bot row, so
    /// every routine route must key the store by that row's canonical id.
    #[test]
    fn id_and_name_addressed_routes_share_one_routine_key() {
        let by_id = bot("bot-1", "alpha");
        let by_name = bot("bot-1", "alpha");
        assert_eq!(routine_owner(&by_id), routine_owner(&by_name));
        assert_eq!(routine_owner(&by_name), "bot-1");
    }

    /// The UI nests the schedule under `trigger.spec`, so a routine created
    /// from the panel must still become due when its interval elapses.
    #[test]
    fn a_ui_interval_routine_is_due_when_its_interval_elapsed() {
        let row = routine_with(
            r#"{"schedule_type":"interval","spec":{"every_seconds":60}}"#,
            "2026-12-17T00:00:00Z",
        );
        let (due, reason) = routine_is_due(&row, at("2026-12-17T00:00:30Z"));
        assert!(!due, "half an interval is not due: {reason}");
        let (due, reason) = routine_is_due(&row, at("2026-12-17T00:01:30Z"));
        assert!(due, "a full interval elapsed: {reason}");

        // Older clients write the interval flat on the trigger; both shapes
        // name the same schedule and must agree.
        let flat = routine_with(r#"{"every_seconds":60}"#, "2026-12-17T00:00:00Z");
        assert!(routine_is_due(&flat, at("2026-12-17T00:01:30Z")).0);
    }

    /// A cron routine fires at its cron instants, not once per calendar day:
    /// a five-minute schedule is due every five minutes.
    #[test]
    fn a_cron_routine_is_due_at_its_next_fire_not_once_a_day() {
        let row = routine_with(
            r#"{"schedule_type":"cron","spec":{"cron":"*/5 * * * *"},"timezone":"UTC"}"#,
            "2026-12-17T00:00:00Z",
        );
        let (due, reason) = routine_is_due(&row, at("2026-12-17T00:03:00Z"));
        assert!(!due, "before the next fire: {reason}");
        let (due, reason) = routine_is_due(&row, at("2026-12-17T00:05:30Z"));
        assert!(due, "the 00:05 fire passed: {reason}");

        let mut ran = row;
        ran.updated_at = Some("2026-12-17T00:05:30Z".to_owned());
        let (due, reason) = routine_is_due(&ran, at("2026-12-17T00:07:00Z"));
        assert!(!due, "already ran after the 00:05 fire: {reason}");
        let (due, reason) = routine_is_due(&ran, at("2026-12-17T00:10:01Z"));
        assert!(due, "the 00:10 fire passed: {reason}");
    }

    #[test]
    fn every_declared_event_filter_is_applied() {
        let bots = vec![bot("bot-1", "alpha"), bot("bot-2", "beta")];
        let mut events = vec![
            event("bot-1", Some("operator"), "bot.paused"),
            event("bot-2", Some("operator"), "bot.paused"),
            event("beta", Some("alpha"), "bot.resumed"),
        ];
        // `target` used to be accepted and ignored; a handle resolves to both
        // the id and the name rows are stored under.
        retain_matching_events(&mut events, &bots, None, None, Some("beta"));
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|event| event.entity_id != "bot-1"));
        retain_matching_events(&mut events, &bots, Some("alpha"), None, None);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "bot.resumed");
        // The event type is matched case-insensitively.
        retain_matching_events(&mut events, &bots, None, Some("BOT.RESUMED"), None);
        assert_eq!(events.len(), 1);
        // An unresolvable reference filters to nothing, never to everything.
        retain_matching_events(&mut events, &bots, None, None, Some("nobody"));
        assert!(events.is_empty());
    }

    #[test]
    fn the_dm_schema_publishes_the_field_the_route_reads() {
        let schema = dm_schema_fields();
        let fields = &schema["fields"];
        assert!(fields.get("message").is_some());
        // `content` is an accepted alias, not a second published name.
        assert!(fields.get("content").is_none());
        assert_eq!(
            fields["message"]["maxLength"],
            json!(phoenix_core::MAX_MESSAGE_CHARS)
        );
        assert_eq!(fields["message"]["aliases"][0], json!("content"));
        assert_eq!(fields["to"]["aliases"][0], json!("target"));
    }

    #[tokio::test]
    async fn a_failed_control_verb_is_never_reported_as_success() {
        let failed = control_verb_answer::<()>(
            Err(phoenix_core::PhoenixError::Invalid(
                "the bot cannot be paused".into(),
            )),
            |_| json!({"escalated": true}),
        );
        assert_eq!(failed.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(failed.into_body(), usize::MAX)
            .await
            .expect("the error body is readable");
        let body: Value = serde_json::from_slice(&body).expect("the error body is JSON");
        assert!(
            body["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("cannot be paused")),
            "the real error is answered: {body}"
        );
        assert!(
            body.get("escalated").is_none(),
            "a failed verb must not carry the success claim: {body}"
        );

        let succeeded = control_verb_answer(Ok(7u8), |n| json!({"escalated": true, "n": n}));
        assert_eq!(succeeded.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn a_bot_storage_error_is_a_server_error_not_a_missing_bot() {
        let missing =
            bot_lookup_answer("alpha", Ok(None)).expect_err("Ok(None) is the only not-found");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let failure = bot_lookup_answer(
            "alpha",
            Err(phoenix_core::PhoenixError::Storage(
                "the bot index is unreadable".into(),
            )),
        )
        .expect_err("a storage error is answered as itself");
        assert_eq!(failure.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::body::to_bytes(failure.into_body(), usize::MAX)
            .await
            .expect("the error body is readable");
        let body: Value = serde_json::from_slice(&body).expect("the error body is JSON");
        assert!(
            !body["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("not found")),
            "a storage error must not read as a missing bot: {body}"
        );

        let found = bot_lookup_answer("alpha", Ok(Some(bot("bot-1", "alpha"))))
            .expect("a stored bot resolves");
        assert_eq!(found.id, "bot-1");
    }
}

#[cfg(test)]
mod managed_subagent_tests {
    use super::*;

    fn row() -> ManagedSubagentRow {
        ManagedSubagentRow {
            id: "msub_a".to_owned(),
            name: "worker-a".to_owned(),
            role: "coder".to_owned(),
            objective: Some("build the thing".to_owned()),
            bot_name: Some("bot-a".to_owned()),
            parent_run_id: None,
            state: "cancelled".to_owned(),
            checkpoint: "{\"step\":3}".to_owned(),
            result: "{\"done\":true}".to_owned(),
            last_heartbeat_at: Some("2026-12-17T00:00:00Z".to_owned()),
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            updated_at: Some("2026-12-17T00:00:00Z".to_owned()),
        }
    }

    #[test]
    fn a_rejected_update_writes_nothing() {
        let mut subagent = row();
        let before = subagent.clone();
        let error = apply_subagent_update(
            &mut subagent,
            UpdateSubagent {
                role: Some("reviewer".to_owned()),
                bot_name: Some("bot-b".to_owned()),
                state: Some("not-a-state".to_owned()),
            },
        )
        .expect_err("an unknown state is rejected");
        assert!(error.contains("not-a-state"), "{error}");
        assert_eq!(
            subagent, before,
            "the 422 must leave role, bot_name and state untouched"
        );
    }

    #[test]
    fn an_accepted_update_applies_every_field() {
        let mut subagent = row();
        apply_subagent_update(
            &mut subagent,
            UpdateSubagent {
                role: Some("reviewer".to_owned()),
                bot_name: Some("bot-b".to_owned()),
                state: Some("active".to_owned()),
            },
        )
        .expect("every field is valid");
        assert_eq!(subagent.role, "reviewer");
        assert_eq!(subagent.bot_name.as_deref(), Some("bot-b"));
        // The identity, checkpoint and result survive the update.
        assert_eq!(subagent.id, "msub_a");
        assert_eq!(subagent.checkpoint, "{\"step\":3}");
        assert_eq!(subagent.result, "{\"done\":true}");
        assert_eq!(subagent.created_at, "2026-12-01T00:00:00Z");
        assert_eq!(subagent.state, "active");
    }

    #[test]
    fn every_declared_state_is_accepted() {
        for state in SUBAGENT_STATES {
            let mut subagent = row();
            apply_subagent_update(
                &mut subagent,
                UpdateSubagent {
                    role: None,
                    bot_name: None,
                    state: Some((*state).to_owned()),
                },
            )
            .unwrap_or_else(|error| panic!("{state} is declared valid: {error}"));
            assert_eq!(subagent.state, *state);
        }
    }

    #[tokio::test]
    async fn a_cancel_answers_what_the_store_said() {
        let cancelled = managed_subagent_cancel_answer("worker-a", Ok(true));
        assert_eq!(cancelled.status(), StatusCode::OK);

        let missing = managed_subagent_cancel_answer("worker-a", Ok(false));
        assert_eq!(
            missing.status(),
            StatusCode::NOT_FOUND,
            "Ok(false) is the only not-found"
        );

        let failed = managed_subagent_cancel_answer(
            "worker-a",
            Err(phoenix_core::PhoenixError::Storage(
                "the subagent table is unreadable".into(),
            )),
        );
        assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[test]
    fn a_subagent_is_only_running_while_its_heartbeat_is_fresh() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-19T12:00:00Z")
            .expect("a fixed clock")
            .with_timezone(&chrono::Utc);
        let fresh =
            (now - chrono::Duration::seconds(SUBAGENT_HEARTBEAT_WINDOW_SECONDS - 1)).to_rfc3339();
        let stale =
            (now - chrono::Duration::seconds(SUBAGENT_HEARTBEAT_WINDOW_SECONDS + 1)).to_rfc3339();
        assert_eq!(
            subagent_liveness("active", Some(&fresh), now),
            SubagentLiveness::Live
        );
        assert_eq!(
            subagent_liveness("active", Some(&stale), now),
            SubagentLiveness::Stale
        );
        assert_eq!(
            subagent_liveness("active", None, now),
            SubagentLiveness::Unknown,
            "no heartbeat is not evidence of life"
        );
        assert_eq!(
            subagent_liveness("active", Some("not a timestamp"), now),
            SubagentLiveness::Unknown
        );
        // A settled row makes no liveness claim, whatever its old heartbeat says.
        assert_eq!(
            subagent_liveness("cancelled", Some(&stale), now),
            SubagentLiveness::Settled
        );
    }

    #[test]
    fn a_stale_row_is_not_reported_as_running() {
        let mut subagent = row();
        subagent.state = "active".into();
        // One window and a minute past it: stale whatever the wall clock says.
        subagent.last_heartbeat_at = Some(
            (chrono::Utc::now()
                - chrono::Duration::seconds(SUBAGENT_HEARTBEAT_WINDOW_SECONDS + 60))
            .to_rfc3339(),
        );
        let stale = subagent_json(&subagent);
        assert_eq!(stale["status"], json!("stalled"));
        assert_eq!(stale["liveness"], json!("stale"));
        assert!(stale["heartbeat_age_seconds"].as_i64().unwrap_or(0) > 0);

        let mut fresh = subagent.clone();
        fresh.last_heartbeat_at = Some(chrono::Utc::now().to_rfc3339());
        let live = subagent_json(&fresh);
        assert_eq!(live["status"], json!("running"));
        assert_eq!(live["liveness"], json!("live"));

        let mut unmeasured = subagent;
        unmeasured.last_heartbeat_at = None;
        let unknown = subagent_json(&unmeasured);
        assert_eq!(unknown["status"], json!("stalled"));
        assert_eq!(unknown["liveness"], json!("unknown"));
        assert_eq!(unknown["heartbeat_age_seconds"], Value::Null);

        // A cancelled row keeps its stored state, not a fabricated stall.
        let mut cancelled = row();
        cancelled.state = "cancelled".into();
        let settled = subagent_json(&cancelled);
        assert_eq!(settled["status"], json!("cancelled"));
        assert_eq!(settled["liveness"], json!("settled"));
    }
}

#[cfg(test)]
mod supervisor_tests {
    use super::*;

    /// The supervisor decides "settled" from one transition table: a state is
    /// terminal exactly when `TaskState::is_terminal` says so. `blocked` has no
    /// outgoing transitions and used to be missing from a hand-written list,
    /// so a blocked task kept its swarm running forever.
    #[test]
    fn terminal_task_states_follow_the_transition_table() {
        for state in [
            TaskState::Completed,
            TaskState::Failed,
            TaskState::Cancelled,
            TaskState::Skipped,
            TaskState::Blocked,
        ] {
            assert!(swarm_task_terminal(state.as_str()), "{state:?} is terminal");
        }
        for state in [
            TaskState::Pending,
            TaskState::Ready,
            TaskState::Running,
            TaskState::WaitingDependency,
            TaskState::Retrying,
            TaskState::Verifying,
        ] {
            assert!(
                !swarm_task_terminal(state.as_str()),
                "{state:?} is not terminal"
            );
        }
        // An unreadable state is not silently treated as terminal.
        assert!(!swarm_task_terminal("not-a-state"));
    }
}
