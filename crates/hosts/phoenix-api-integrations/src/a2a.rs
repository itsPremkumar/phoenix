use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/protocols/a2a/cards",
            get(list_cards).post(register_card),
        )
        .route("/api/protocols/a2a/cards/{agent_id}", get(get_card))
        .route("/api/protocols/a2a/delegate", post(delegate))
        .route("/api/protocols/a2a/tasks", post(create_task))
}

fn bot_card(bot: &phoenix_storage_surrealdb::BotRow) -> Value {
    let skills: Vec<String> = serde_json::from_str(&bot.skills).unwrap_or_default();
    let toolsets: Vec<String> = serde_json::from_str(&bot.toolsets).unwrap_or_default();
    json!({
        "agent_id": bot.name,
        "name": bot.display_name.clone().unwrap_or_else(|| bot.name.clone()),
        "description": bot.soul,
        "role": bot.role,
        "state": bot.state,
        "provider": "phoenix",
        "version": bot.version,
        // Flat fields the console's toCard() reads — previously only nested
        // under capabilities, so skills were always empty in the UI.
        "skills": skills,
        "availability": if bot.state == "active" && bot.paused_at.is_none() { "available" } else { "unavailable" },
        "supported_protocols": ["a2a"],
        "input_schema": {},
        "output_schema": {},
        "auth_mode": "none",
        "endpoint_url": Value::Null,
        "created_at": Value::Null,
        "capabilities": {
            "skills": skills,
            "toolsets": toolsets,
        },
    })
}

fn merge_registered(registered: &BTreeMap<String, Value>) -> Vec<Value> {
    registered.values().cloned().collect()
}

/// Does a capability card advertise `skill`?
///
/// Cards carry skills as bare strings or as objects (`{name, id, skill}`) at the
/// top level, and bot cards also nest them under `capabilities.skills`. The
/// comparison is case-insensitive, matching the peer-network skill filter.
fn card_has_skill(card: &Value, skill: &str) -> bool {
    fn entry_matches(entry: &Value, skill: &str) -> bool {
        match entry {
            Value::String(value) => value.eq_ignore_ascii_case(skill),
            Value::Object(fields) => ["name", "id", "skill"].iter().any(|key| {
                fields
                    .get(*key)
                    .and_then(Value::as_str)
                    .is_some_and(|value| value.eq_ignore_ascii_case(skill))
            }),
            _ => false,
        }
    }
    fn list_matches(list: Option<&Value>, skill: &str) -> bool {
        list.and_then(Value::as_array)
            .is_some_and(|entries| entries.iter().any(|entry| entry_matches(entry, skill)))
    }
    list_matches(card.get("skills"), skill)
        || list_matches(card.get("capabilities"), skill)
        || list_matches(
            card.get("capabilities")
                .and_then(|value| value.get("skills")),
            skill,
        )
}

async fn list_cards(
    State(state): State<AppState>,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    let skill_filter = params
        .get("skill_filter")
        .map(String::as_str)
        .map(str::trim)
        .filter(|skill| !skill.is_empty());
    let mut cards: Vec<Value> = state
        .store
        .list_bots(None, None, 500)
        .await
        .map(|bots| bots.iter().map(bot_card).collect())
        .unwrap_or_default();
    let registered = state.a2a_cards.read().await;
    cards.extend(merge_registered(&registered));
    if let Some(skill) = skill_filter {
        cards.retain(|card| card_has_skill(card, skill));
    }
    Json(json!({"cards": cards, "count": cards.len()})).into_response()
}

async fn get_card(State(state): State<AppState>, Path(agent_id): Path<String>) -> Response {
    if let Some(card) = state.a2a_cards.read().await.get(&agent_id) {
        return Json(card.clone()).into_response();
    }
    match state.store.get_bot_by_name(&agent_id).await {
        Ok(Some(bot)) => Json(bot_card(&bot)).into_response(),
        _ => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": format!("no capability card for `{agent_id}`")})),
        )
            .into_response(),
    }
}

async fn register_card(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    // The console posts a flat card {agent_id,name,description,skills,...};
    // older callers wrapped it as {agent_id, card:{...}}. Accept both.
    let agent_id = body
        .get("agent_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if agent_id.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "agent_id must not be empty"})),
        )
            .into_response();
    }
    let mut card = body.get("card").cloned().unwrap_or_else(|| body.clone());
    if let Value::Object(fields) = &mut card {
        fields
            .entry("agent_id".to_string())
            .or_insert(Value::String(agent_id.clone()));
    }
    state
        .a2a_cards
        .write()
        .await
        .insert(agent_id.clone(), card.clone());
    (
        StatusCode::CREATED,
        Json(json!({"status": "registered", "card": card})),
    )
        .into_response()
}

async fn delegate(State(state): State<AppState>, Json(body): Json<Value>) -> Response {
    // Console sends {sender_agent_id,target_agent_id,task_objective,...};
    // older callers send {capability,instruction,agent_id,...}. Accept both.
    let instruction = body
        .get("instruction")
        .or_else(|| body.get("task_objective"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let capability = body.get("capability").and_then(Value::as_str).unwrap_or("");
    let agent_id = body
        .get("agent_id")
        .or_else(|| body.get("target_agent_id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let correlation_id = body
        .get("correlation_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    if instruction.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "instruction must not be empty"})),
        )
            .into_response();
    }
    let bots = match state.store.list_bots(None, None, 500).await {
        Ok(bots) => bots,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response();
        }
    };
    let chosen = if let Some(agent_id) = agent_id.as_deref() {
        bots.into_iter().find(|bot| bot.name == agent_id)
    } else if !capability.is_empty() {
        let scored = bots
            .into_iter()
            .filter(|bot| bot.state == "active" && bot.paused_at.is_none())
            .map(|bot| {
                let skills: Vec<String> = serde_json::from_str(&bot.skills).unwrap_or_default();
                let capabilities: Vec<String> =
                    serde_json::from_str(&bot.capabilities).unwrap_or_default();
                let skill_hit = skills
                    .iter()
                    .any(|skill| skill.eq_ignore_ascii_case(&capability));
                let role_hit = bot.role.eq_ignore_ascii_case(&capability);
                let capability_hit = capabilities.iter().any(|entry| entry.contains(&capability));
                let score =
                    (skill_hit as usize) * 4 + (role_hit as usize) * 2 + capability_hit as usize;
                (score, bot)
            })
            .max_by_key(|(score, _)| *score);
        // Reject a score-0 match instead of silently delegating to an arbitrary
        // last active bot with a success status.
        scored.and_then(|(score, bot)| if score > 0 { Some(bot) } else { None })
    } else {
        None
    };
    let Some(bot) = chosen else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": format!("no capability card matches `{capability}`")
            })),
        )
            .into_response();
    };
    let request_id = phoenix_core::MemoryId::new().simple();
    match state
        .store
        .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
            swarm_id: None,
            topic: None,
            from_bot: "a2a",
            to_bot: Some(bot.name.as_str()),
            kind: Some("task"),
            content: instruction,
            payload: Some(&json!({"capability": capability, "protocol": "a2a"})),
            correlation_id: correlation_id.as_deref(),
        })
        .await
    {
        Ok(message) => (
            StatusCode::CREATED,
            Json(json!({
                "request_id": request_id,
                "status": "accepted",
                "deliverable": Value::Null,
                "evidence": [],
                "error": Value::Null,
                "execution_seconds": 0,
                "timestamp": chrono::Utc::now().timestamp(),
                // Compatibility fields for older callers.
                "delegated_to": bot.name,
                "message_id": message.id,
                "correlation_id": message.correlation_id,
            })),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct CreateTaskRequest {
    agent_id: String,
    instruction: String,
    correlation_id: Option<String>,
}

async fn create_task(
    State(state): State<AppState>,
    Json(request): Json<CreateTaskRequest>,
) -> Response {
    match state
        .store
        .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
            swarm_id: None,
            topic: None,
            from_bot: "a2a",
            to_bot: Some(request.agent_id.as_str()),
            kind: Some("task"),
            content: &request.instruction,
            payload: Some(&json!({"protocol": "a2a"})),
            correlation_id: request.correlation_id.as_deref(),
        })
        .await
    {
        Ok(message) => (
            StatusCode::CREATED,
            Json(json!({
                "message_id": message.id,
                "agent_id": request.agent_id,
                "status": message.status,
            })),
        )
            .into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": error.to_string()})),
        )
            .into_response(),
    }
}

pub use phoenix_api_kernel::CardRegistry;

#[cfg(test)]
mod tests {
    use super::card_has_skill;
    use serde_json::json;

    #[test]
    fn a_skill_filter_matches_strings_objects_and_nested_capability_skills() {
        let card = json!({
            "skills": ["Research", {"id": "summarize", "name": "Summarizer"}],
            "capabilities": {"skills": ["translate"], "toolsets": ["web"]},
        });
        assert!(
            card_has_skill(&card, "research"),
            "string skills match case-insensitively"
        );
        assert!(
            card_has_skill(&card, "summarize"),
            "a skill object matches by id"
        );
        assert!(
            card_has_skill(&card, "Summarizer"),
            "a skill object matches by name"
        );
        assert!(
            card_has_skill(&card, "translate"),
            "capabilities.skills is searched"
        );
        assert!(!card_has_skill(&card, "web"), "toolsets are not skills");
        assert!(!card_has_skill(&card, "missing"));
    }

    #[test]
    fn a_card_without_a_matching_skill_is_not_reported_as_matching() {
        assert!(!card_has_skill(&json!({"agent_id": "a"}), "research"));
        assert!(!card_has_skill(&json!({"skills": []}), "research"));
        assert!(
            !card_has_skill(&json!({"skills": "research"}), "research"),
            "a non-list is not a skill list"
        );
    }
}
