//! The A2A protocol routes: capability cards and delegation.
//!
//! A2A is how one agent discovers what another can do and hands it work. The card
//! plane here is built from the live workforce roster — every bot *is* a capability
//! card — with explicit registrations layered on top. Delegation picks a card by
//! capability match and delivers the task to that bot's inbox on the agent-message
//! plane, so an A2A handoff is just a routed message with a receipt.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

/// The A2A protocol routes.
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

/// One capability card, as the roster projects it.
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
        "capabilities": {
            "skills": skills,
            "toolsets": toolsets,
        },
    })
}

fn merge_registered(registered: &BTreeMap<String, Value>) -> Vec<Value> {
    registered.values().cloned().collect()
}

/// Every capability card: the live bot roster plus explicit registrations.
async fn list_cards(State(state): State<AppState>) -> Response {
    let mut cards: Vec<Value> = state
        .store
        .list_bots(None, None, 500)
        .await
        .map(|bots| bots.iter().map(bot_card).collect())
        .unwrap_or_default();
    let registered = state.a2a_cards.read().await;
    cards.extend(merge_registered(&registered));
    Json(json!({"cards": cards, "count": cards.len()})).into_response()
}

/// One agent's card.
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

#[derive(Deserialize)]
struct RegisterCardRequest {
    agent_id: String,
    card: Value,
}

/// Register (or replace) an explicit capability card.
async fn register_card(
    State(state): State<AppState>,
    Json(request): Json<RegisterCardRequest>,
) -> Response {
    if request.agent_id.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "agent_id must not be empty"})),
        )
            .into_response();
    }
    let mut card = request.card;
    if let Value::Object(fields) = &mut card {
        fields
            .entry("agent_id".to_string())
            .or_insert(Value::String(request.agent_id.clone()));
    }
    state
        .a2a_cards
        .write()
        .await
        .insert(request.agent_id.clone(), card.clone());
    (StatusCode::CREATED, Json(card)).into_response()
}

#[derive(Deserialize)]
struct DelegateRequest {
    /// What the delegated task needs. Matched against card capabilities and roles.
    capability: String,
    /// The task instruction delivered to the chosen agent's inbox.
    instruction: String,
    /// Explicit agent selection; when absent the best capability match wins.
    agent_id: Option<String>,
    correlation_id: Option<String>,
}

/// Delegate a task: pick a card and deliver the work to its inbox.
async fn delegate(State(state): State<AppState>, Json(request): Json<DelegateRequest>) -> Response {
    if request.instruction.trim().is_empty() {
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
    let chosen = if let Some(agent_id) = request.agent_id.as_deref() {
        bots.into_iter().find(|bot| bot.name == agent_id)
    } else {
        bots.into_iter()
            .filter(|bot| bot.state == "active" && bot.paused_at.is_none())
            .max_by_key(|bot| {
                let skills: Vec<String> = serde_json::from_str(&bot.skills).unwrap_or_default();
                let capabilities: Vec<String> =
                    serde_json::from_str(&bot.capabilities).unwrap_or_default();
                let skill_hit = skills
                    .iter()
                    .any(|skill| skill.eq_ignore_ascii_case(&request.capability));
                let role_hit = bot.role.eq_ignore_ascii_case(&request.capability);
                let capability_hit = capabilities
                    .iter()
                    .any(|entry| entry.contains(&request.capability));
                (skill_hit as usize) * 4 + (role_hit as usize) * 2 + capability_hit as usize
            })
    };
    let Some(bot) = chosen else {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(json!({
                "error": format!("no capability card matches `{}`", request.capability)
            })),
        )
            .into_response();
    };
    match state
        .store
        .send_agent_message(
            None,
            None,
            "a2a",
            Some(&bot.name),
            Some("task"),
            &request.instruction,
            Some(&json!({"capability": request.capability, "protocol": "a2a"})),
            request.correlation_id.as_deref(),
        )
        .await
    {
        Ok(message) => (
            StatusCode::CREATED,
            Json(json!({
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

/// Create an A2A task: deliver an instruction to an agent's inbox and report the
/// message id the sender correlates on.
async fn create_task(
    State(state): State<AppState>,
    Json(request): Json<CreateTaskRequest>,
) -> Response {
    match state
        .store
        .send_agent_message(
            None,
            None,
            "a2a",
            Some(&request.agent_id),
            Some("task"),
            &request.instruction,
            Some(&json!({"protocol": "a2a"})),
            request.correlation_id.as_deref(),
        )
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

/// The shared card registry carried on the app state.
pub(crate) type CardRegistry = Arc<tokio::sync::RwLock<BTreeMap<String, Value>>>;
