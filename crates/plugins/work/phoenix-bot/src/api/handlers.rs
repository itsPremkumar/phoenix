//! Axum HTTP handler implementations for bot routes.
//!
//! The bot's surface lives with the bot, so these handlers are the only
//! implementation of the bot's HTTP contract. The host's routes call the same
//! service.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::domain::{BotPatch, BotState, NewBot};
use crate::services::BotService;

#[derive(Clone)]
pub struct ApiState {
    pub service: Arc<BotService>,
}

#[derive(Deserialize)]
pub struct ListBotsQuery {
    pub status: Option<String>,
    pub department: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
pub(crate) struct BotInboxQuery {
    pub unread_only: Option<bool>,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
pub(crate) struct BotLimitQuery {
    pub limit: Option<usize>,
}

/// A request to move a bot to another state.
#[derive(Deserialize)]
pub struct TransitionRequest {
    pub target_state: String,
    pub reason: Option<String>,
}

/// A request to pause a bot.
#[derive(Deserialize)]
pub(crate) struct PauseRequest {
    pub reason: Option<String>,
}

/// A request to engage or release the fleet's kill switch.
#[derive(Deserialize)]
pub(crate) struct BotKillSwitchRequest {
    pub active: bool,
    pub reason: Option<String>,
}

/// A bot's heartbeat.
#[derive(Deserialize)]
pub(crate) struct BotHeartbeatRequest {
    pub task_id: Option<String>,
    pub details: Option<String>,
}

fn error_response(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "detail": message, "error": message }))).into_response()
}

/// Whether an error means "there is no such bot", or something went wrong.
fn not_found_or_error(status: StatusCode, error: &str) -> Response {
    if error.contains("not found") {
        error_response(StatusCode::NOT_FOUND, error)
    } else {
        error_response(status, error)
    }
}

pub(crate) async fn list_bots(
    State(state): State<ApiState>,
    Query(query): Query<ListBotsQuery>,
) -> Response {
    match state
        .service
        .list_bots(
            query.status.as_deref(),
            query.department.as_deref(),
            query.limit.unwrap_or(200),
        )
        .await
    {
        Ok(bots) => Json(json!({
            "bots": bots,
            "data": bots,
            "count": bots.len(),
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn create_bot(State(state): State<ApiState>, Json(request): Json<NewBot>) -> Response {
    match state.service.create_bot(request).await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => error_response(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn get_bot(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.get_bot(&id).await {
        Ok(Some(bot)) => {
            // The unread count and the usage are read, not invented. They used
            // to be written into the response as zeros, which is how a panel
            // showed "0 unread" for a bot with a full inbox.
            let unread = state
                .service
                .get_inbox(&bot.id, true, 1)
                .await
                .map(|inbox| inbox.unread_count)
                .unwrap_or(0);
            let usage = state
                .service
                .get_performance(&bot.id)
                .await
                .map(|performance| performance.usage)
                .unwrap_or_default();
            let mut val = serde_json::to_value(&bot).unwrap_or(json!({}));
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "data".into(),
                    serde_json::to_value(&bot).unwrap_or(json!({})),
                );
                obj.insert("unread_messages".into(), json!(unread));
                obj.insert(
                    "usage".into(),
                    serde_json::to_value(&usage).unwrap_or(json!({})),
                );
            }
            Json(val).into_response()
        }
        Ok(None) => error_response(StatusCode::NOT_FOUND, "bot not found"),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn patch_bot(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(patch): Json<BotPatch>,
) -> Response {
    match state.service.patch_bot(&id, patch, "operator").await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => error_response(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn transition_bot(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(request): Json<TransitionRequest>,
) -> Response {
    let Some(target) = BotState::parse(request.target_state.trim()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "the target state must be active, sleeping, suspended or archived",
        );
    };
    match state
        .service
        .transition_bot(&id, target, request.reason.as_deref(), "operator")
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => not_found_or_error(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn pause_bot(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(request): Json<PauseRequest>,
) -> Response {
    let reason = request
        .reason
        .unwrap_or_else(|| "paused by the operator".to_string());
    match state.service.pause_bot(&id, &reason, "operator").await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => not_found_or_error(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn resume_bot(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.resume_bot(&id, "operator").await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => not_found_or_error(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn archive_bot(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(request): Json<PauseRequest>,
) -> Response {
    let reason = request
        .reason
        .unwrap_or_else(|| "archived by the operator".to_string());
    match state.service.archive_bot(&id, &reason, "operator").await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => not_found_or_error(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn delete_bot(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.delete_bot(&id, "operator").await {
        Ok(true) => Json(json!({ "deleted": true, "id": id })).into_response(),
        Ok(false) => not_found_or_error(StatusCode::NOT_FOUND, "there is no such bot"),
        Err(err) => not_found_or_error(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn heartbeat_bot(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(request): Json<BotHeartbeatRequest>,
) -> Response {
    match state
        .service
        .heartbeat_bot(&id, request.task_id.as_deref(), request.details.as_deref())
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => not_found_or_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_events(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(query): Query<BotLimitQuery>,
) -> Response {
    match state.service.list_events(&id, query.limit.unwrap_or(100)).await {
        Ok(events) => Json(json!({
            "events": events,
            "data": events,
            "count": events.len(),
        }))
        .into_response(),
        Err(err) => not_found_or_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_soul_revisions(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(query): Query<BotLimitQuery>,
) -> Response {
    match state
        .service
        .list_soul_revisions(&id, query.limit.unwrap_or(50))
        .await
    {
        Ok(revisions) => Json(json!({
            "revisions": revisions,
            "data": revisions,
            "count": revisions.len(),
        }))
        .into_response(),
        Err(err) => not_found_or_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_routines(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Response {
    match state.service.list_routines(&id).await {
        Ok(routines) => Json(json!({
            "routines": routines,
            "data": routines,
            "count": routines.len(),
        }))
        .into_response(),
        Err(err) => not_found_or_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_model_config(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Response {
    match state.service.get_model_config(&id).await {
        Ok(config) => Json(json!({
            "bot_name": id,
            "config": config,
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_state(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    // The bot's state: whether it is running, paused, or finished.
    //
    // It used to be called `mode`, which meant three different things in this
    // tree - the bot's lifecycle state, the focus mode the bot selects, and
    // the chat-agent switch. It is `state` now.
    match state.service.get_bot(&id).await {
        Ok(Some(bot)) => Json(json!({
            "bot_id": bot.id,
            "name": bot.name,
            "state": bot.state,
            "paused": bot.paused,
            "paused_reason": bot.paused_reason,
            "role": bot.role,
            "department": bot.department,
            "model": bot.model,
            "max_concurrency": bot.max_concurrency,
            "dispatchable": bot.dispatchable,
            "alive": bot.alive,
            "memory_scope": bot.memory_scope(),
        }))
        .into_response(),
        Ok(None) => error_response(StatusCode::NOT_FOUND, "bot not found"),
        Err(err) => not_found_or_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_capabilities(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.get_capabilities(&id).await {
        Ok(caps) => Json(json!(caps)).into_response(),
        Err(err) => not_found_or_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_performance(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.get_performance(&id).await {
        Ok(perf) => Json(json!(perf)).into_response(),
        Err(err) => not_found_or_error(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_health_overview(State(state): State<ApiState>) -> Response {
    match state.service.get_health_overview().await {
        Ok(overview) => Json(json!(overview)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_kill_switch(State(state): State<ApiState>) -> Response {
    match state.service.get_kill_switch().await {
        Ok(switch_state) => Json(json!(switch_state)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn set_kill_switch(
    State(state): State<ApiState>,
    Json(request): Json<BotKillSwitchRequest>,
) -> Response {
    match state
        .service
        .set_kill_switch(request.active, request.reason.as_deref(), "operator")
        .await
    {
        Ok(switch_state) => Json(json!(switch_state)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_inbox(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(query): Query<BotInboxQuery>,
) -> Response {
    match state
        .service
        .get_inbox(
            &id,
            query.unread_only.unwrap_or(true),
            query.limit.unwrap_or(100),
        )
        .await
    {
        Ok(inbox) => Json(json!({
            "messages": inbox.messages,
            "data": inbox.messages,
            "unread_count": inbox.unread_count,
            "count": inbox.messages.len(),
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}
