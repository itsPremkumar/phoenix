use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::domain::{BotPatch, BotProfile, BotState, NewBot};
use crate::services::{
    BotLogLine, BotService, BotSettingView, BotSettingsError, RosterAgent, RosterPatch,
    SectionView, DEFAULT_BOT_LOG_LINES,
};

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

#[derive(Deserialize)]
pub struct TransitionRequest {
    pub target_state: String,
    pub reason: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct PauseRequest {
    pub reason: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct BotKillSwitchRequest {
    pub active: bool,
    pub reason: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct BotHeartbeatRequest {
    pub task_id: Option<String>,
    pub details: Option<String>,
}

fn error_response(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "detail": message, "error": message }))).into_response()
}

/// Turn a bot lookup into the bot, or the status its typed outcome earns.
///
/// `Ok(None)` is the only miss - it alone answers 404. A store `Err` keeps its
/// 500 and its context even when the text happens to say "not found", because
/// the text of an error is not a classification.
fn resolved_bot(
    result: Result<Option<BotProfile>, String>,
    id_or_name: &str,
) -> Result<BotProfile, (StatusCode, String)> {
    match result {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err((
            StatusCode::NOT_FOUND,
            format!("bot not found: {id_or_name}"),
        )),
        Err(error) => Err((StatusCode::INTERNAL_SERVER_ERROR, error)),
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
            // A failed inbox or usage read is an error, never a zero: "no
            // unread messages" and "the inbox could not be read" lead to
            // opposite decisions. The host route propagates these too.
            let unread = match state.service.get_inbox(&bot.id, true, 1).await {
                Ok(inbox) => inbox.unread_count,
                Err(err) => {
                    return error_response(StatusCode::INTERNAL_SERVER_ERROR, &err);
                }
            };
            let usage = match state.service.get_performance(&bot.id).await {
                Ok(performance) => performance.usage,
                Err(err) => {
                    return error_response(StatusCode::INTERNAL_SERVER_ERROR, &err);
                }
            };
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
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state
        .service
        .transition_bot(&bot.id, target, request.reason.as_deref(), "operator")
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => error_response(StatusCode::BAD_REQUEST, &err),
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
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state.service.pause_bot(&bot.id, &reason, "operator").await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => error_response(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn resume_bot(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state.service.resume_bot(&bot.id, "operator").await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => error_response(StatusCode::BAD_REQUEST, &err),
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
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state
        .service
        .archive_bot(&bot.id, &reason, "operator")
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => error_response(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn delete_bot(State(state): State<ApiState>, Path(id): Path<String>) -> Response {
    match state.service.delete_bot(&id, "operator").await {
        Ok(true) => Json(json!({ "deleted": true, "id": id })).into_response(),
        Ok(false) => error_response(StatusCode::NOT_FOUND, "there is no such bot"),
        Err(err) => error_response(StatusCode::BAD_REQUEST, &err),
    }
}

pub(crate) async fn heartbeat_bot(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Json(request): Json<BotHeartbeatRequest>,
) -> Response {
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state
        .service
        .heartbeat_bot(
            &bot.id,
            request.task_id.as_deref(),
            request.details.as_deref(),
        )
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_events(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(query): Query<BotLimitQuery>,
) -> Response {
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state
        .service
        .list_events(&bot.id, query.limit.unwrap_or(100))
        .await
    {
        Ok(events) => Json(json!({
            "events": events,
            "data": events,
            "count": events.len(),
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_soul_revisions(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(query): Query<BotLimitQuery>,
) -> Response {
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state
        .service
        .list_soul_revisions(&bot.id, query.limit.unwrap_or(50))
        .await
    {
        Ok(revisions) => Json(json!({
            "revisions": revisions,
            "data": revisions,
            "count": revisions.len(),
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_routines(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Response {
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state.service.list_routines(&bot.id).await {
        Ok(routines) => Json(json!({
            "routines": routines,
            "data": routines,
            "count": routines.len(),
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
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
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    Json(json!({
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
    .into_response()
}

pub(crate) async fn get_capabilities(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Response {
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state.service.get_capabilities(&bot.id).await {
        Ok(caps) => Json(json!(caps)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_performance(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Response {
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state.service.get_performance(&bot.id).await {
        Ok(perf) => Json(json!(perf)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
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
    let bot = match resolved_bot(state.service.get_bot(&id).await, &id) {
        Ok(bot) => bot,
        Err((status, message)) => return error_response(status, &message),
    };
    match state
        .service
        .get_inbox(
            &bot.id,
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
        // The bot was resolved above, so a failure here is the message store
        // failing - never a miss.
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PutBotSettingRequest {
    pub value: serde_json::Value,
    pub expected_version: Option<i64>,
}

fn settings_error_response(error: &BotSettingsError) -> Response {
    match error {
        BotSettingsError::BotNotFound => error_response(StatusCode::NOT_FOUND, "bot not found"),
        BotSettingsError::UnknownSection(section) => error_response(
            StatusCode::NOT_FOUND,
            &format!("unknown bot settings section `{section}`"),
        ),
        BotSettingsError::InvalidValue(message) => error_response(StatusCode::BAD_REQUEST, message),
        BotSettingsError::Conflict(message) => error_response(StatusCode::CONFLICT, message),
        BotSettingsError::Storage(message) => {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, message)
        }
    }
}

fn setting_entry_response(entry: BotSettingView) -> Response {
    Json(json!({
        "ok": true,
        "section": entry.section,
        "value": entry.value,
        "version": entry.version,
        "updated_at": entry.updated_at,
    }))
    .into_response()
}

pub(crate) async fn get_bot_settings(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Response {
    match state.service.list_bot_settings(&id).await {
        Ok(index) => Json(json!({
            "ok": true,
            "sections": index.sections,
            "versions": index.versions,
        }))
        .into_response(),
        Err(error) => settings_error_response(&error),
    }
}

pub(crate) async fn get_bot_setting(
    State(state): State<ApiState>,
    Path((id, section)): Path<(String, String)>,
) -> Response {
    match state.service.get_bot_setting(&id, &section).await {
        Ok(entry) => setting_entry_response(entry),
        Err(error) => settings_error_response(&error),
    }
}

pub(crate) async fn put_bot_setting(
    State(state): State<ApiState>,
    Path((id, section)): Path<(String, String)>,
    payload: Result<Json<PutBotSettingRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match payload {
        Ok(payload) => payload,
        // The rejection's own text can echo the submitted value, so the answer
        // states the expected shape without repeating anything the body held.
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "the settings body must be a JSON object with a `value` field and an optional integer `expected_version`",
            );
        }
    };
    match state
        .service
        .put_bot_setting(&id, &section, request.value, request.expected_version)
        .await
    {
        Ok(entry) => setting_entry_response(entry),
        Err(error) => settings_error_response(&error),
    }
}

pub(crate) async fn get_bot_logs(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    Query(query): Query<BotLimitQuery>,
) -> Response {
    match state
        .service
        .list_bot_logs(&id, query.limit.unwrap_or(DEFAULT_BOT_LOG_LINES))
        .await
    {
        Ok(events) => {
            let lines: Vec<BotLogLine> = events.iter().map(BotLogLine::from_event).collect();
            Json(json!({ "lines": lines, "next_cursor": null })).into_response()
        }
        Err(error) => settings_error_response(&error),
    }
}

/// Map a roster failure onto the contract: unknown rows are 404, caller
/// mistakes are 400, and everything else is the repository's reason at 502.
fn roster_error_response(error: &str) -> Response {
    if error.contains("not found") {
        error_response(StatusCode::NOT_FOUND, error)
    } else if error.contains("must not be blank") || error.contains("already exists") {
        error_response(StatusCode::BAD_REQUEST, error)
    } else {
        error_response(StatusCode::BAD_GATEWAY, error)
    }
}

fn malformed_roster_body() -> Response {
    error_response(
        StatusCode::BAD_REQUEST,
        "the roster body must be a JSON object with optional `section_id`, `hidden`, `pinned`, `sort_order` and `is_default` fields",
    )
}

pub(crate) async fn get_bot_roster(State(state): State<ApiState>) -> Response {
    match state.service.list_roster().await {
        Ok(snapshot) => Json(snapshot).into_response(),
        Err(error) => roster_error_response(&error),
    }
}

pub(crate) async fn patch_bot_roster(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    payload: Result<Json<RosterPatch>, JsonRejection>,
) -> Response {
    let Json(patch) = match payload {
        Ok(payload) => payload,
        Err(_) => return malformed_roster_body(),
    };
    match state.service.patch_roster(&id, patch).await {
        Ok(row) => Json(RosterAgent::from_row(&row)).into_response(),
        Err(error) => roster_error_response(&error),
    }
}

pub(crate) async fn list_bot_sections(State(state): State<ApiState>) -> Response {
    match state.service.list_sections().await {
        Ok(sections) => {
            let views: Vec<SectionView> = sections.into_iter().map(SectionView::from).collect();
            Json(views).into_response()
        }
        Err(error) => roster_error_response(&error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateBotSectionRequest {
    pub name: String,
}

pub(crate) async fn create_bot_section(
    State(state): State<ApiState>,
    payload: Result<Json<CreateBotSectionRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "the section body must be a JSON object with a `name` field",
            );
        }
    };
    if request.name.trim().is_empty() {
        return error_response(
            StatusCode::BAD_REQUEST,
            "the section name must not be blank",
        );
    }
    match state.service.create_section(&request.name).await {
        Ok(row) => Json(SectionView::from(row)).into_response(),
        Err(error) => roster_error_response(&error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdateBotSectionRequest {
    pub name: Option<String>,
    pub sort_order: Option<i64>,
}

pub(crate) async fn update_bot_section(
    State(state): State<ApiState>,
    Path(id): Path<String>,
    payload: Result<Json<UpdateBotSectionRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match payload {
        Ok(payload) => payload,
        Err(_) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "the section body must be a JSON object with an optional `name` and `sort_order`",
            );
        }
    };
    if request
        .name
        .as_deref()
        .is_some_and(|name| name.trim().is_empty())
    {
        return error_response(
            StatusCode::BAD_REQUEST,
            "the section name must not be blank",
        );
    }
    match state
        .service
        .update_section(&id, request.name.as_deref(), request.sort_order)
        .await
    {
        Ok(row) => Json(SectionView::from(row)).into_response(),
        Err(error) => roster_error_response(&error),
    }
}

pub(crate) async fn delete_bot_section(
    State(state): State<ApiState>,
    Path(id): Path<String>,
) -> Response {
    match state.service.delete_section(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error_response(StatusCode::NOT_FOUND, "section not found"),
        Err(error) => roster_error_response(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A miss is a 404 only because the lookup answered `None`; a store
    /// failure keeps its 500 and its context even when the text says
    /// "not found" - the outcome classifies, never the message.
    #[test]
    fn a_typed_miss_is_404_and_a_store_failure_naming_not_found_stays_500() {
        let unknown = resolved_bot(Ok(None), "ghost");
        let (status, message) = unknown.unwrap_err();
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(
            message.contains("ghost"),
            "the miss names the bot: {message}"
        );

        let failure = resolved_bot(
            Err("the message store is unavailable: table not found".to_string()),
            "ghost",
        );
        let (status, message) = failure.unwrap_err();
        assert_eq!(
            status,
            StatusCode::INTERNAL_SERVER_ERROR,
            "a store failure must never be masked as a miss: {message}"
        );
    }
}
