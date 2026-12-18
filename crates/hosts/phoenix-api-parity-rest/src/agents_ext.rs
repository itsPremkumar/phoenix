use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};

use phoenix_core::PhoenixError;
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::{BotPatch, BotRepository, BotRow};

use super::{
    bad, conflict, created, journal, ledger_for, load, map_error, mutate_with_state, not_found, ok,
    record_json, required_str,
};
use crate::AppState;

const DEFINITION: &str = "agent_definition";
const AGENT_EXTENSION: &str = "phoenix_custom_agent";

fn bot_repository(state: &AppState, principal: &Principal) -> std::sync::Arc<dyn BotRepository> {
    state
        .bots()
        .scoped_to(&crate::memory_owner_for_principal(principal))
}

fn normalized_name(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn parse_string_list(value: Option<&Value>, field: &str) -> Result<Option<Vec<String>>, Response> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_null() {
        return Ok(None);
    }
    let Some(values) = value.as_array() else {
        return Err(bad(format!(
            "`{field}` must be an array of strings or null"
        )));
    };
    if values.len() > 128 {
        return Err(bad(format!("`{field}` may contain at most 128 entries")));
    }
    let mut parsed = Vec::with_capacity(values.len());
    for item in values {
        let Some(item) = item.as_str() else {
            return Err(bad(format!("every `{field}` entry must be a string")));
        };
        let item = item.trim();
        if item.is_empty() || item.len() > 128 {
            return Err(bad(format!("every `{field}` entry must be 1-128 bytes")));
        }
        parsed.push(item.to_owned());
    }
    parsed.sort();
    parsed.dedup();
    Ok(Some(parsed))
}

fn bot_extension(bot: &BotRow) -> Option<Value> {
    let metadata: Value = serde_json::from_str(bot.metadata.as_deref()?).ok()?;
    metadata.get(AGENT_EXTENSION).cloned()
}

fn is_custom_agent(bot: &BotRow) -> bool {
    bot_extension(bot)
        .as_ref()
        .and_then(|value| value.get("managed_by"))
        .and_then(Value::as_str)
        == Some("alpha_agents_api")
}

fn bot_response(bot: &BotRow) -> Result<Value, PhoenixError> {
    let extension = bot_extension(bot).unwrap_or_else(|| json!({}));
    let read_list = |raw: &str, field: &str| {
        serde_json::from_str::<Vec<String>>(raw).map_err(|error| {
            PhoenixError::Invalid(format!(
                "custom agent `{}` has invalid persisted `{field}`: {error}",
                bot.name
            ))
        })
    };
    let stored_toolsets = read_list(&bot.toolsets, "toolsets")?;
    let tool_groups = if stored_toolsets.is_empty() {
        Value::Null
    } else if stored_toolsets.len() == 1
        && stored_toolsets
            .first()
            .is_some_and(|toolset| toolset == "__phoenix_deny_all__")
    {
        json!([])
    } else {
        json!(stored_toolsets)
    };
    let skills = if extension
        .get("skills_unrestricted")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        Value::Null
    } else {
        json!(read_list(&bot.skills, "skills")?)
    };
    Ok(json!({
        "name": bot.name,
        "display_name": bot.display_name,
        "description": extension.get("description").and_then(Value::as_str).unwrap_or_default(),
        "model": bot.model,
        "tool_groups": tool_groups,
        "skills": skills,
        "allowed_subagents": extension.get("allowed_subagents").cloned().unwrap_or(Value::Null),
        "model_settings": extension.get("model_settings").cloned().unwrap_or(Value::Null),
        "thinking_enabled": extension.get("thinking_enabled").cloned().unwrap_or(Value::Null),
        "reasoning_effort": extension.get("reasoning_effort").cloned().unwrap_or(Value::Null),
        "soul": bot.soul,
    }))
}

fn legacy_response(name: &str, body: &Value) -> Value {
    json!({
        "name": name,
        "display_name": body.get("display_name").cloned().unwrap_or(Value::Null),
        "description": body.get("description").and_then(Value::as_str).unwrap_or_default(),
        "model": body.get("model").cloned().unwrap_or(Value::Null),
        "tool_groups": body.get("tool_groups").cloned().unwrap_or(Value::Null),
        "skills": body.get("skills").cloned().unwrap_or(Value::Null),
        "allowed_subagents": body.get("allowed_subagents").cloned().unwrap_or(Value::Null),
        "model_settings": body.get("model_settings").cloned().unwrap_or(Value::Null),
        "thinking_enabled": body.get("thinking_enabled").cloned().unwrap_or(Value::Null),
        "reasoning_effort": body.get("reasoning_effort").cloned().unwrap_or(Value::Null),
        "soul": body.get("prompt").or_else(|| body.get("soul")).cloned().unwrap_or(Value::Null),
        "tools": body.get("tools").cloned().unwrap_or_else(|| json!([])),
        "runtime_state": "legacy_definition_not_yet_migrated",
    })
}

fn validate_model(state: &AppState, model: Option<&str>) -> Result<(), Response> {
    let Some(model) = model.map(str::trim).filter(|model| !model.is_empty()) else {
        return Ok(());
    };
    if state.config.models.iter().any(|candidate| {
        candidate.id == model || candidate.aliases.iter().any(|alias| alias == model)
    }) {
        Ok(())
    } else {
        Err(bad(format!(
            "unknown model `{model}`; choose a configured model id or alias"
        )))
    }
}

fn validate_model_settings(value: Option<&Value>) -> Result<(), Response> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let Some(settings) = value.as_object() else {
        return Err(bad("`model_settings` must be an object or null"));
    };
    for key in settings.keys() {
        if key != "temperature" && key != "max_tokens" {
            return Err(bad(format!("unsupported model_settings field `{key}`; supported fields are temperature and max_tokens")));
        }
    }
    if let Some(value) = settings.get("temperature").filter(|value| !value.is_null()) {
        let Some(temperature) = value.as_f64() else {
            return Err(bad("`model_settings.temperature` must be a number or null"));
        };
        if !temperature.is_finite() || !(0.0..=2.0).contains(&temperature) {
            return Err(bad("`model_settings.temperature` must be between 0 and 2"));
        }
    }
    if let Some(value) = settings.get("max_tokens").filter(|value| !value.is_null()) {
        let Some(max_tokens) = value.as_u64() else {
            return Err(bad(
                "`model_settings.max_tokens` must be a positive integer or null",
            ));
        };
        if max_tokens == 0 || max_tokens > 200_000 {
            return Err(bad(
                "`model_settings.max_tokens` must be between 1 and 200000",
            ));
        }
    }
    Ok(())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/agents/check", get(check_definitions))
        .route("/api/agents", post(create_definition))
        .route(
            "/api/agents/{name}",
            get(get_definition)
                .put(update_definition)
                .delete(delete_definition),
        )
}

pub async fn custom_agent_catalog(
    state: &AppState,
    principal: &Principal,
) -> Result<Vec<Value>, PhoenixError> {
    let bots = bot_repository(state, principal)
        .list_bots(Some("active"), None, 500)
        .await?;
    let mut entries: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
    for bot in bots
        .iter()
        .filter(|bot| is_custom_agent(bot) && bot.archived_at.is_none())
    {
        entries.insert(bot.name.clone(), bot_response(bot)?);
    }
    if let Some(ledger) = state.capability_ledger.as_ref() {
        let legacy = ledger
            .scoped_to(&crate::memory_owner_for_principal(principal))
            .list(DEFINITION, None, 500)
            .await?;
        for record in legacy {
            if record.state != "deleted" {
                entries
                    .entry(record.record_id.clone())
                    .or_insert_with(|| legacy_response(&record.record_id, &record.body));
            }
        }
    }
    Ok(entries.into_values().collect())
}

fn validate_name(name: &str) -> Result<(), Response> {
    if name.is_empty() || name.len() > 64 {
        return Err(bad("`name` must be 1-64 characters"));
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(bad("`name` may contain letters, digits and dashes only"));
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct AgentNameQuery {
    name: String,
}

async fn check_definitions(
    State(state): State<AppState>,
    principal: Principal,
    axum::extract::Query(query): axum::extract::Query<AgentNameQuery>,
) -> Response {
    if let Err(response) = validate_name(&query.name) {
        return response;
    }
    let name = normalized_name(&query.name);
    let repository = bot_repository(&state, &principal);
    match repository.get_bot_by_name(&name).await {
        Ok(Some(_)) => {
            return ok(json!({"available": false, "name": name}));
        }
        Ok(_) => {}
        Err(error) => return map_error(error),
    }
    let legacy_definition = if let Some(ledger) = state.capability_ledger.as_ref() {
        match ledger
            .scoped_to(&crate::memory_owner_for_principal(&principal))
            .get(DEFINITION, &name)
            .await
        {
            Ok(definition) => definition,
            Err(error) => return map_error(error),
        }
    } else {
        None
    };
    ok(json!({
        "available": legacy_definition.is_none_or(|record| record.state == "deleted"),
        "name": name,
    }))
}

/// Whether a failed create lost the `UNIQUE(owner, name)` race.
///
/// The SurrealDB repository surfaces an index violation as a storage error
/// whose message names the conflicting index ("already contains" / "unique");
/// some callers pre-check and return an `Invalid` "already exists" instead.
/// Matching here turns both into a 409 rather than the 500 the generic
/// `map_error` would produce.
fn is_duplicate_bot_error(error: &PhoenixError) -> bool {
    match error {
        PhoenixError::Invalid(message) => message.contains("already exists"),
        PhoenixError::Conflict(_) => true,
        PhoenixError::Storage(message) => {
            let message = message.to_ascii_lowercase();
            message.contains("already contains") || message.contains("unique")
        }
        _ => false,
    }
}

/// The 409 body for an occupied name, naming the way out when the occupant is
/// an archived row: `DELETE /api/agents/{name}` purges it.
async fn name_taken(state: &AppState, principal: &Principal, name: &str) -> Response {
    let archived = match bot_repository(state, principal).get_bot_by_name(name).await {
        Ok(Some(bot)) => bot.archived_at.is_some() || bot.state == "archived",
        _ => false,
    };
    if archived {
        conflict(format!(
            "agent `{name}` is archived; DELETE /api/agents/{name} frees the name before re-creating it"
        ))
    } else {
        conflict(format!("agent definition `{name}` already exists"))
    }
}

async fn create_definition(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<Value>,
) -> Response {
    let name = match required_str(&body, "name") {
        Ok(name) => name,
        Err(response) => return response,
    };
    if let Err(response) = validate_name(&name) {
        return response;
    }
    let prompt = match body
        .get("soul")
        .and_then(Value::as_str)
        .or_else(|| body.get("prompt").and_then(Value::as_str))
    {
        Some(prompt) => prompt.trim(),
        None => return bad("`soul` or `prompt` must be a string"),
    };
    if prompt.len() > 32 * 1024 {
        return bad("`prompt` must be at most 32768 bytes");
    }
    if let Some(value) = body.get("display_name") {
        if !value.is_null() && value.as_str().is_none_or(|name| name.len() > 128) {
            return bad("`display_name` must be at most 128 bytes or null");
        }
    }
    if let Some(value) = body.get("model") {
        if !value.is_null() && value.as_str().is_none_or(|model| model.len() > 256) {
            return bad("`model` must be at most 256 bytes or null");
        }
    }
    if let Some(ledger) = state.capability_ledger.as_ref() {
        match ledger
            .scoped_to(&crate::memory_owner_for_principal(&principal))
            .get(DEFINITION, &normalized_name(&name))
            .await
        {
            Ok(Some(record)) if record.state != "deleted" => {
                return conflict(format!("agent definition `{name}` already exists"));
            }
            Ok(Some(_)) => {}
            Ok(None) => {}
            Err(error) => return map_error(error),
        }
    }
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Err(response) = validate_model(&state, model) {
        return response;
    }
    let tool_groups = match parse_string_list(body.get("tool_groups"), "tool_groups") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let tools = match parse_string_list(body.get("tools"), "tools") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let skills = match parse_string_list(body.get("skills"), "skills") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let allowed_subagents =
        match parse_string_list(body.get("allowed_subagents"), "allowed_subagents") {
            Ok(value) => value,
            Err(response) => return response,
        };
    let skills_unrestricted = body.get("skills").is_none_or(Value::is_null);
    let normalized = normalized_name(&name);
    let description = body
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if body
        .get("description")
        .is_some_and(|value| !value.is_null() && value.as_str().is_none())
    {
        return bad("`description` must be a string or null");
    }
    if description.len() > 8 * 1024 {
        return bad("`description` must be at most 8192 bytes");
    }
    if let Err(response) = validate_model_settings(body.get("model_settings")) {
        return response;
    }
    if body
        .get("thinking_enabled")
        .is_some_and(|value| !value.is_null() && !value.is_boolean())
    {
        return bad("`thinking_enabled` must be a boolean or null");
    }
    if let Some(value) = body.get("reasoning_effort") {
        if !value.is_null() && !matches!(value.as_str(), Some("low" | "medium" | "high")) {
            return bad("`reasoning_effort` must be low, medium, high, or null");
        }
    }
    let mut metadata = json!({});
    metadata[AGENT_EXTENSION] = json!({
        "managed_by": "alpha_agents_api",
        "description": description,
        "allowed_subagents": allowed_subagents,
        "skills_unrestricted": skills_unrestricted,
        "model_settings": body.get("model_settings").cloned().unwrap_or(Value::Null),
        "thinking_enabled": body.get("thinking_enabled").cloned().unwrap_or(Value::Null),
        "reasoning_effort": body.get("reasoning_effort").cloned().unwrap_or(Value::Null),
    });
    if let Some(object) = body.as_object() {
        if let Some(extra) = object.get("metadata").filter(|value| value.is_object()) {
            metadata["alpha_metadata"] = extra.clone();
        }
    }
    let mut requested_toolsets = tool_groups.unwrap_or_default();
    if let Some(tools) = tools {
        requested_toolsets.extend(tools);
    }
    requested_toolsets.sort();
    requested_toolsets.dedup();
    if requested_toolsets.is_empty()
        && (body.get("tool_groups").is_some_and(Value::is_array)
            || body.get("tools").is_some_and(Value::is_array))
    {
        requested_toolsets.push("__phoenix_deny_all__".into());
    }
    match bot_repository(&state, &principal)
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: &normalized,
            display_name: body.get("display_name").and_then(Value::as_str),
            role: "general",
            soul: Some(&prompt),
            model,
            department: Some("custom"),
            capabilities: &[],
            toolsets: &requested_toolsets,
            skills: &skills.unwrap_or_default(),
            budget: None,
            max_concurrency: 1,
            metadata: Some(&metadata),
            actor: &crate::memory_owner_for_principal(&principal),
        })
        .await
    {
        Ok(bot) => match bot_response(&bot) {
            Ok(response) => created(response),
            Err(error) => map_error(error),
        },
        Err(error) if is_duplicate_bot_error(&error) => {
            name_taken(&state, &principal, &normalized).await
        }
        Err(error) => map_error(error),
    }
}

async fn get_definition(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    if let Err(response) = validate_name(&name) {
        return response;
    }
    let name = normalized_name(&name);
    match bot_repository(&state, &principal)
        .get_bot_by_name(&name)
        .await
    {
        Ok(Some(bot)) if is_custom_agent(&bot) && bot.archived_at.is_none() => {
            return match bot_response(&bot) {
                Ok(response) => ok(response),
                Err(error) => map_error(error),
            };
        }
        Ok(_) => {}
        Err(error) => return map_error(error),
    }
    let Some(ledger) = state
        .capability_ledger
        .as_ref()
        .map(|ledger| ledger.scoped_to(&crate::memory_owner_for_principal(&principal)))
    else {
        return ok(json!({
            "name": name,
            "definition": Value::Null,
            "source": "no custom agent profile exists",
        }));
    };
    match ledger.get(DEFINITION, &name).await {
        Ok(Some(record)) if record.state != "deleted" => ok(legacy_response(&name, &record.body)),
        Ok(Some(_)) => not_found(format!("agent definition `{name}`")),
        Ok(None) => ok(json!({
            "name": name,
            "definition": Value::Null,
            "source": "not in the custom-agent profile or legacy definition ledger; built-in roles are served by GET /api/agents",
        })),
        Err(error) => map_error(error),
    }
}

async fn update_definition(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    if let Err(response) = validate_name(&name) {
        return response;
    }
    let name = normalized_name(&name);
    let repository = bot_repository(&state, &principal);
    let bot = match repository.get_bot_by_name(&name).await {
        Ok(Some(bot)) if is_custom_agent(&bot) && bot.archived_at.is_none() => bot,
        Ok(_) => return legacy_update(&state, &principal, &name, &body).await,
        Err(error) => return map_error(error),
    };
    let mut metadata: Value = match bot.metadata.as_deref() {
        Some(value) => match serde_json::from_str::<Value>(value) {
            Ok(value) if value.is_object() => value,
            _ => {
                return crate::api_error(
                    axum::http::StatusCode::CONFLICT,
                    "custom agent metadata is corrupt",
                )
            }
        },
        None => json!({}),
    };
    let mut extension = metadata
        .get(AGENT_EXTENSION)
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let mut patch = BotPatch::default();
    if let Some(value) = body.get("display_name") {
        let Some(display_name) = value.as_str().or_else(|| value.is_null().then_some("")) else {
            return bad("`display_name` must be a string or null");
        };
        if display_name.len() > 128 {
            return bad("`display_name` must be at most 128 bytes");
        }
        patch.display_name = Some(display_name.to_owned());
    }
    if let Some(value) = body.get("description") {
        let Some(description) = value.as_str().or_else(|| value.is_null().then_some("")) else {
            return bad("`description` must be a string or null");
        };
        if description.len() > 8 * 1024 {
            return bad("`description` must be at most 8192 bytes");
        }
        extension["description"] = json!(description);
    }
    if let Some(value) = body.get("soul").or_else(|| body.get("prompt")) {
        let Some(soul) = value.as_str() else {
            return bad("`soul` must be a string");
        };
        if soul.len() > 32 * 1024 {
            return bad("`soul` must be at most 32768 bytes");
        }
        patch.soul = Some(soul.to_owned());
    }
    if let Some(value) = body.get("model") {
        let Some(model) = value.as_str().or_else(|| value.is_null().then_some("")) else {
            return bad("`model` must be a string or null");
        };
        let model = model.trim();
        if let Err(response) = validate_model(&state, (!model.is_empty()).then_some(model)) {
            return response;
        }
        patch.model = Some(model.to_owned());
    }
    if let Some(value) = body.get("tool_groups") {
        if value.is_null() {
            patch.toolsets = Some(Vec::new());
        } else {
            let values = match parse_string_list(Some(value), "tool_groups") {
                Ok(Some(values)) => values,
                Ok(None) => Vec::new(),
                Err(response) => return response,
            };
            patch.toolsets = Some(if values.is_empty() {
                vec!["__phoenix_deny_all__".into()]
            } else {
                values
            });
        }
    }
    if let Some(value) = body.get("tools") {
        let values = match parse_string_list(Some(value), "tools") {
            Ok(Some(values)) => values,
            Ok(None) => Vec::new(),
            Err(response) => return response,
        };
        let mut toolsets = patch.toolsets.take().unwrap_or_default();
        toolsets.extend(values);
        toolsets.sort();
        toolsets.dedup();
        patch.toolsets = Some(if toolsets.is_empty() {
            vec!["__phoenix_deny_all__".into()]
        } else {
            toolsets
        });
    }
    if let Some(value) = body.get("skills") {
        patch.skills = Some(match parse_string_list(Some(value), "skills") {
            Ok(Some(values)) => values,
            Ok(None) => Vec::new(),
            Err(response) => return response,
        });
        extension["skills_unrestricted"] = json!(value.is_null());
    }
    if let Some(value) = body.get("allowed_subagents") {
        extension["allowed_subagents"] = match parse_string_list(Some(value), "allowed_subagents") {
            Ok(Some(values)) => json!(values),
            Ok(None) => Value::Null,
            Err(response) => return response,
        };
    }
    if let Some(value) = body.get("model_settings") {
        if let Err(response) = validate_model_settings(Some(value)) {
            return response;
        }
        if value.is_null() {
            extension["model_settings"] = Value::Null;
        } else {
            let mut merged = extension
                .get("model_settings")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(update) = value.as_object() {
                for (key, setting) in update {
                    if setting.is_null() {
                        merged.remove(key);
                    } else {
                        merged.insert(key.clone(), setting.clone());
                    }
                }
            }
            extension["model_settings"] = Value::Object(merged);
        }
    }
    if let Some(value) = body.get("thinking_enabled") {
        if !value.is_null() && !value.is_boolean() {
            return bad("`thinking_enabled` must be a boolean or null");
        }
        extension["thinking_enabled"] = value.clone();
    }
    if let Some(value) = body.get("reasoning_effort") {
        if !value.is_null() && !matches!(value.as_str(), Some("low" | "medium" | "high")) {
            return bad("`reasoning_effort` must be low, medium, high, or null");
        }
        extension["reasoning_effort"] = value.clone();
    }
    metadata[AGENT_EXTENSION] = extension;
    patch.metadata = Some(metadata);
    match repository
        .patch_bot(
            &bot.id,
            patch,
            &crate::memory_owner_for_principal(&principal),
        )
        .await
    {
        Ok(updated) => match bot_response(&updated) {
            Ok(response) => ok(response),
            Err(error) => map_error(error),
        },
        Err(error) => map_error(error),
    }
}

async fn delete_definition(
    State(state): State<AppState>,
    principal: Principal,
    Path(name): Path<String>,
) -> Response {
    if let Err(response) = validate_name(&name) {
        return response;
    }
    let name = normalized_name(&name);
    let repository = bot_repository(&state, &principal);
    match repository.get_bot_by_name(&name).await {
        // DELETE is a delete: the row and its name-keyed dependents go, so the
        // name is free afterwards. Archiving kept the UNIQUE(owner, name) row
        // behind with no unarchive route, which made the name unusable.
        // Archived rows are purged too - that is the way out of an archive.
        Ok(Some(bot)) if is_custom_agent(&bot) => {
            match repository
                .delete_bot(&bot.id, &crate::memory_owner_for_principal(&principal))
                .await
            {
                Ok(true) => ok(json!({"name": name, "deleted": true})),
                Ok(false) => not_found(format!("agent definition `{name}`")),
                Err(error) => map_error(error),
            }
        }
        Ok(_) => {
            crate::routes::require_ledger!(ledger, &state, &principal);
            match mutate_with_state(&ledger, DEFINITION, &name, Some("deleted"), |body| {
                body["deleted_at"] = json!(crate::routes::iso_now());
                Ok(())
            })
            .await
            {
                Ok(_) => {
                    let _ = journal(&ledger, DEFINITION, &name, "agent_deleted", json!({})).await;
                    ok(json!({"name": name, "deleted": true, "legacy_definition": true}))
                }
                Err(response) => response,
            }
        }
        Err(error) => map_error(error),
    }
}

async fn legacy_update(
    state: &AppState,
    principal: &Principal,
    name: &str,
    body: &Value,
) -> Response {
    crate::routes::require_ledger!(ledger, state, principal);
    if let Err(response) = load(&ledger, DEFINITION, name).await {
        return response;
    }
    match mutate_with_state(&ledger, DEFINITION, name, Some("defined"), |current| {
        for key in [
            "prompt",
            "model",
            "tools",
            "description",
            "display_name",
            "tool_groups",
            "skills",
            "allowed_subagents",
            "model_settings",
            "thinking_enabled",
            "reasoning_effort",
        ] {
            if let Some(value) = body.get(key) {
                current[key] = value.clone();
            }
        }
        current["updated_at"] = json!(crate::routes::iso_now());
        Ok(())
    })
    .await
    {
        Ok(record) => {
            let _ = journal(&ledger, DEFINITION, name, "agent_updated", json!({})).await;
            ok(record_json(&record))
        }
        Err(response) => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_index_failures_are_name_conflicts_not_server_errors() {
        // The repository surfaces the UNIQUE(owner, name) violation as a
        // storage error naming the index.
        assert!(is_duplicate_bot_error(&PhoenixError::Storage(
            "Database index `bot_owner_name` already contains [owner, coder]".into()
        )));
        assert!(is_duplicate_bot_error(&PhoenixError::Storage(
            "the unique index rejected the row".into()
        )));
        // A caller that pre-checks reports it as invalid input.
        assert!(is_duplicate_bot_error(&PhoenixError::Invalid(
            "bot `coder` already exists".into()
        )));
        assert!(is_duplicate_bot_error(&PhoenixError::Conflict(
            "name taken".into()
        )));
        // Unrelated failures stay server errors.
        assert!(!is_duplicate_bot_error(&PhoenixError::Storage(
            "connection reset by peer".into()
        )));
        assert!(!is_duplicate_bot_error(&PhoenixError::NotFound {
            entity: "bot",
            id: "coder".into(),
        }));
        assert!(!is_duplicate_bot_error(&PhoenixError::Invalid(
            "`name` must be 1-64 characters".into()
        )));
    }
}
