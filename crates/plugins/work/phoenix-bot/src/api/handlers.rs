use axum::{
    extract::{rejection::JsonRejection, FromRequestParts, Path, Query, State},
    http::{request::Parts, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use phoenix_security::identity::Principal;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::domain::{transition_plan, validate_bot_patch, BotPatch, BotProfile, BotState, NewBot};
use crate::services::{
    BotLogLine, BotService, BotSettingView, BotSettingsError, RosterAgent, RosterPatch,
    SectionView, DEFAULT_BOT_LOG_LINES,
};

#[derive(Clone)]
pub struct ApiState {
    pub service: Arc<BotService>,
}

/// The authenticated caller, read from the request extensions the host auth
/// middleware populates.
///
/// The identity is the host's `Principal`; a missing or anonymous principal is
/// refused here with the same 401 the host middleware answers, so no route can
/// reach the service without an authenticated caller even when the router is
/// exercised without that middleware.
impl FromRequestParts<ApiState> for Principal {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &ApiState,
    ) -> Result<Self, Self::Rejection> {
        match parts.extensions.get::<Principal>().cloned() {
            Some(principal) if principal.is_authenticated() => Ok(principal),
            _ => Err(error_response(
                StatusCode::UNAUTHORIZED,
                "authentication required",
            )),
        }
    }
}

/// One authenticated call: the service bound to the caller's owner scope and
/// the owner scope itself, which is also the actor recorded on mutations.
struct Caller {
    owner: String,
    service: BotService,
}

impl Caller {
    /// Resolve the caller's owner scope.
    ///
    /// Owning principals (sessions, personal access tokens) are scoped to
    /// their own id; service principals keep the installation scope - the same
    /// mapping the host applies in `memory_owner_for_principal`.
    fn resolve(state: &ApiState, principal: &Principal) -> Self {
        let owner = if principal.can_own_resources() {
            principal.id.to_string()
        } else {
            phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE.to_string()
        };
        Self {
            service: state.service.scoped_to(&owner),
            owner,
        }
    }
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

/// The typed failure of one bot route: the status is chosen by the outcome,
/// never by the prose of a store error.
enum BotRouteError {
    /// The lookup answered `None`: the bot does not exist.
    NotFound(String),
    /// The request was refused before it could reach the store.
    BadRequest(String),
    /// The store failed after the request was accepted.
    Internal(String),
}

impl BotRouteError {
    fn into_response(self) -> Response {
        match self {
            Self::NotFound(message) => error_response(StatusCode::NOT_FOUND, &message),
            Self::BadRequest(message) => error_response(StatusCode::BAD_REQUEST, &message),
            Self::Internal(message) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &message),
        }
    }
}

/// Turn a bot lookup into the bot, or the status its typed outcome earns.
///
/// `Ok(None)` is the only miss - it alone answers 404. A store `Err` keeps its
/// 500 and its context even when the text happens to say "not found", because
/// the text of an error is not a classification.
fn resolved_bot(
    result: Result<Option<BotProfile>, String>,
    id_or_name: &str,
) -> Result<BotProfile, BotRouteError> {
    match result {
        Ok(Some(bot)) => Ok(bot),
        Ok(None) => Err(BotRouteError::NotFound(format!(
            "bot not found: {id_or_name}"
        ))),
        Err(error) => Err(BotRouteError::Internal(error)),
    }
}

/// Resolve a route's id-or-name to the canonical bot.
async fn require_bot(service: &BotService, id_or_name: &str) -> Result<BotProfile, BotRouteError> {
    resolved_bot(service.get_bot(id_or_name).await, id_or_name)
}

pub(crate) async fn list_bots(
    State(state): State<ApiState>,
    principal: Principal,
    Query(query): Query<ListBotsQuery>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller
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

pub(crate) async fn create_bot(
    State(state): State<ApiState>,
    principal: Principal,
    Json(mut request): Json<NewBot>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    // The recorded actor is the authenticated caller, never a body field the
    // client could set to someone else's identity.
    request.actor = caller.owner.clone();
    if let Err(error) = request.validate() {
        return BotRouteError::BadRequest(error).into_response();
    }
    // A duplicate name is the caller's mistake, not a store outage.
    match caller.service.get_bot(&request.name).await {
        Ok(Some(existing)) => {
            return BotRouteError::BadRequest(format!(
                "a bot named `{}` already exists",
                existing.name
            ))
            .into_response()
        }
        Ok(None) => {}
        Err(error) => return BotRouteError::Internal(error).into_response(),
    }
    match caller.service.create_bot(request).await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => {
            BotRouteError::Internal(format!("failed to create the bot: {err}")).into_response()
        }
    }
}

pub(crate) async fn get_bot(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller.service.get_bot(&id).await {
        Ok(Some(bot)) => {
            // A failed inbox or usage read is an error, never a zero: "no
            // unread messages" and "the inbox could not be read" lead to
            // opposite decisions. The host route propagates these too.
            let unread = match caller.service.get_inbox(&bot.id, true, 1).await {
                Ok(inbox) => inbox.unread_count,
                Err(err) => {
                    return error_response(StatusCode::INTERNAL_SERVER_ERROR, &err);
                }
            };
            let usage = match caller.service.get_performance(&bot.id).await {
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
    principal: Principal,
    Path(id): Path<String>,
    Json(patch): Json<BotPatch>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    if let Err(error) = validate_bot_patch(&patch) {
        return BotRouteError::BadRequest(error).into_response();
    }
    match caller
        .service
        .patch_bot(&bot.id, patch, &caller.owner)
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => BotRouteError::Internal(format!("failed to update bot '{}': {err}", bot.name))
            .into_response(),
    }
}

pub(crate) async fn transition_bot(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
    Json(request): Json<TransitionRequest>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let Some(target) = BotState::parse(request.target_state.trim()) else {
        return BotRouteError::BadRequest(
            "the target state must be active, sleeping, suspended or archived".to_string(),
        )
        .into_response();
    };
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    // Refuse an unreachable target before the store is asked, so the answer
    // names the reason instead of a 200 that keeps the old state.
    if let Err(reason) = transition_plan(bot.state, bot.paused, target) {
        return BotRouteError::BadRequest(reason).into_response();
    }
    match caller
        .service
        .transition_bot(&bot.id, target, request.reason.as_deref(), &caller.owner)
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => {
            BotRouteError::Internal(format!("failed to transition bot '{}': {err}", bot.name))
                .into_response()
        }
    }
}

pub(crate) async fn pause_bot(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
    Json(request): Json<PauseRequest>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let reason = request
        .reason
        .unwrap_or_else(|| "paused by the operator".to_string());
    if reason.trim().is_empty() {
        return BotRouteError::BadRequest("pausing a bot requires a reason".to_string())
            .into_response();
    }
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller
        .service
        .pause_bot(&bot.id, &reason, &caller.owner)
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => BotRouteError::Internal(format!("failed to pause bot '{}': {err}", bot.name))
            .into_response(),
    }
}

pub(crate) async fn resume_bot(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller.service.resume_bot(&bot.id, &caller.owner).await {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => BotRouteError::Internal(format!("failed to resume bot '{}': {err}", bot.name))
            .into_response(),
    }
}

pub(crate) async fn archive_bot(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
    Json(request): Json<PauseRequest>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let reason = request
        .reason
        .unwrap_or_else(|| "archived by the operator".to_string());
    if reason.trim().is_empty() {
        return BotRouteError::BadRequest("archiving a bot requires a reason".to_string())
            .into_response();
    }
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller
        .service
        .archive_bot(&bot.id, &reason, &caller.owner)
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => BotRouteError::Internal(format!("failed to archive bot '{}': {err}", bot.name))
            .into_response(),
    }
}

pub(crate) async fn delete_bot(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller.service.delete_bot(&bot.id, &caller.owner).await {
        Ok(true) => Json(json!({ "deleted": true, "id": bot.id })).into_response(),
        Ok(false) => BotRouteError::NotFound(format!("there is no such bot: {id}")).into_response(),
        Err(err) => BotRouteError::Internal(format!("failed to delete bot '{}': {err}", bot.name))
            .into_response(),
    }
}

pub(crate) async fn heartbeat_bot(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
    Json(request): Json<BotHeartbeatRequest>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller
        .service
        .heartbeat_bot(
            &bot.id,
            request.task_id.as_deref(),
            request.details.as_deref(),
        )
        .await
    {
        Ok(bot) => Json(json!({ "bot": bot, "data": bot })).into_response(),
        Err(err) => BotRouteError::Internal(format!(
            "failed to record heartbeat for bot '{}': {err}",
            bot.name
        ))
        .into_response(),
    }
}

pub(crate) async fn get_events(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
    Query(query): Query<BotLimitQuery>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller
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
    principal: Principal,
    Path(id): Path<String>,
    Query(query): Query<BotLimitQuery>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller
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
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller.service.list_routines(&bot.id).await {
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
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller.service.get_model_config(&bot.id).await {
        Ok(config) => Json(json!({
            "bot_name": bot.name,
            "config": config,
        }))
        .into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_state(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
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
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller.service.get_capabilities(&bot.id).await {
        Ok(caps) => Json(json!(caps)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_performance(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller.service.get_performance(&bot.id).await {
        Ok(perf) => Json(json!(perf)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_health_overview(
    State(state): State<ApiState>,
    principal: Principal,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller.service.get_health_overview().await {
        Ok(overview) => Json(json!(overview)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_kill_switch(
    State(state): State<ApiState>,
    principal: Principal,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller.service.get_kill_switch().await {
        Ok(switch_state) => Json(json!(switch_state)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn set_kill_switch(
    State(state): State<ApiState>,
    principal: Principal,
    Json(request): Json<BotKillSwitchRequest>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller
        .service
        .set_kill_switch(request.active, request.reason.as_deref(), &caller.owner)
        .await
    {
        Ok(switch_state) => Json(json!(switch_state)).into_response(),
        Err(err) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &err),
    }
}

pub(crate) async fn get_inbox(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
    Query(query): Query<BotInboxQuery>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let bot = match require_bot(&caller.service, &id).await {
        Ok(bot) => bot,
        Err(error) => return error.into_response(),
    };
    match caller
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
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller.service.list_bot_settings(&id).await {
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
    principal: Principal,
    Path((id, section)): Path<(String, String)>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller.service.get_bot_setting(&id, &section).await {
        Ok(entry) => setting_entry_response(entry),
        Err(error) => settings_error_response(&error),
    }
}

pub(crate) async fn put_bot_setting(
    State(state): State<ApiState>,
    principal: Principal,
    Path((id, section)): Path<(String, String)>,
    payload: Result<Json<PutBotSettingRequest>, JsonRejection>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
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
    match caller
        .service
        .put_bot_setting(&id, &section, request.value, request.expected_version)
        .await
    {
        Ok(entry) => setting_entry_response(entry),
        Err(error) => settings_error_response(&error),
    }
}

/// Mirror of the host `/api/bots/{id}/logs` handler. Same contract: lines
/// are the bot's events newest-first with no invented `level`, `component`
/// is `bot.events`, `at` is RFC3339, `next_cursor` is always `null` (no
/// pagination), and `level`/`component` query parameters are accepted and
/// ignored (the panel filters client-side; only `limit` applies). The
/// caller is scoped to its owner above, and a missing principal is refused
/// by the `Principal` extractor, so an unknown or foreign bot answers the
/// same typed 404 without revealing it.
pub(crate) async fn get_bot_logs(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
    Query(query): Query<BotLimitQuery>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller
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

pub(crate) async fn get_bot_roster(
    State(state): State<ApiState>,
    principal: Principal,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller.service.list_roster().await {
        Ok(snapshot) => Json(snapshot).into_response(),
        Err(error) => roster_error_response(&error),
    }
}

pub(crate) async fn patch_bot_roster(
    State(state): State<ApiState>,
    principal: Principal,
    Path(id): Path<String>,
    payload: Result<Json<RosterPatch>, JsonRejection>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    let Json(patch) = match payload {
        Ok(payload) => payload,
        Err(_) => return malformed_roster_body(),
    };
    match caller.service.patch_roster(&id, patch).await {
        Ok(row) => Json(RosterAgent::from_row(&row)).into_response(),
        Err(error) => roster_error_response(&error),
    }
}

pub(crate) async fn list_bot_sections(
    State(state): State<ApiState>,
    principal: Principal,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller.service.list_sections().await {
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
    principal: Principal,
    payload: Result<Json<CreateBotSectionRequest>, JsonRejection>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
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
    match caller.service.create_section(&request.name).await {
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
    principal: Principal,
    Path(id): Path<String>,
    payload: Result<Json<UpdateBotSectionRequest>, JsonRejection>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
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
    match caller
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
    principal: Principal,
    Path(id): Path<String>,
) -> Response {
    let caller = Caller::resolve(&state, &principal);
    match caller.service.delete_section(&id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error_response(StatusCode::NOT_FOUND, "section not found"),
        Err(error) => roster_error_response(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{
        BotEvent, BotInbox, BotModelConfig, BotPerformance, BotRoutine, FleetHealthOverview,
        KillSwitchState, ProfileRevision,
    };
    use crate::storage::BotProfileRepository;
    use async_trait::async_trait;
    use phoenix_storage_surrealdb::{BotRosterRow, BotRoutineRow, BotSectionRow, BotSettingsRow};
    use std::sync::Arc;

    /// One bot, with switches for the two failure modes a route must tell
    /// apart: a store that cannot read and a store that cannot write.
    #[derive(Clone)]
    struct RouteRepository {
        bot: BotProfile,
        fail_reads: bool,
        fail_mutations: bool,
    }

    impl Default for RouteRepository {
        fn default() -> Self {
            Self {
                bot: BotProfile {
                    id: "bot_ops".to_string(),
                    name: "ops".to_string(),
                    ..BotProfile::default()
                },
                fail_reads: false,
                fail_mutations: false,
            }
        }
    }

    impl RouteRepository {
        fn state(&self) -> ApiState {
            ApiState {
                service: Arc::new(BotService::new(Arc::new(self.clone()))),
            }
        }

        fn mutation(&self) -> Result<BotProfile, String> {
            if self.fail_mutations {
                Err("the bot store is unavailable".to_string())
            } else {
                Ok(self.bot.clone())
            }
        }
    }

    fn unused() -> String {
        "not used by these tests".to_string()
    }

    /// The caller every direct handler call represents. The routes only need
    /// an authenticated principal; the fake repository is single-owner.
    fn caller() -> Principal {
        Principal::local_operator()
    }

    #[async_trait]
    impl BotProfileRepository for RouteRepository {
        fn scoped_to(&self, _owner_id: &str) -> Arc<dyn BotProfileRepository> {
            Arc::new(self.clone())
        }

        async fn get_bot(&self, id_or_name: &str) -> Result<Option<BotProfile>, String> {
            if self.fail_reads {
                return Err("the bot store is unavailable".to_string());
            }
            Ok(
                (id_or_name == self.bot.id || id_or_name == self.bot.name)
                    .then(|| self.bot.clone()),
            )
        }

        async fn list_bots(
            &self,
            _state: Option<&str>,
            _department: Option<&str>,
            _limit: usize,
        ) -> Result<Vec<BotProfile>, String> {
            Ok(vec![self.bot.clone()])
        }

        async fn get_health_overview(&self) -> Result<FleetHealthOverview, String> {
            Err(unused())
        }

        async fn get_inbox(
            &self,
            _bot_id: &str,
            _unread_only: bool,
            _limit: usize,
        ) -> Result<BotInbox, String> {
            Err(unused())
        }

        async fn get_performance(&self, _id_or_name: &str) -> Result<BotPerformance, String> {
            Err(unused())
        }

        async fn create_bot(&self, _request: NewBot) -> Result<BotProfile, String> {
            self.mutation()
        }

        async fn patch_bot(
            &self,
            _id: &str,
            _patch: BotPatch,
            _actor: &str,
        ) -> Result<BotProfile, String> {
            self.mutation()
        }

        async fn pause_bot(
            &self,
            _id: &str,
            _reason: &str,
            _actor: &str,
        ) -> Result<BotProfile, String> {
            self.mutation()
        }

        async fn resume_bot(&self, _id: &str, _actor: &str) -> Result<BotProfile, String> {
            self.mutation()
        }

        async fn wake_bot(&self, _id: &str, _actor: &str) -> Result<BotProfile, String> {
            self.mutation()
        }

        async fn archive_bot(
            &self,
            _id: &str,
            _reason: &str,
            _actor: &str,
        ) -> Result<BotProfile, String> {
            self.mutation()
        }

        async fn delete_bot(&self, _id: &str, _actor: &str) -> Result<bool, String> {
            if self.fail_mutations {
                Err("the bot store is unavailable".to_string())
            } else {
                Ok(true)
            }
        }

        async fn transition_bot(
            &self,
            _id: &str,
            _target: BotState,
            _reason: Option<&str>,
            _actor: &str,
        ) -> Result<BotProfile, String> {
            self.mutation()
        }

        async fn heartbeat_bot(
            &self,
            _id: &str,
            _task_id: Option<&str>,
            _details: Option<&str>,
        ) -> Result<BotProfile, String> {
            self.mutation()
        }

        async fn list_events(&self, _bot_id: &str, _limit: usize) -> Result<Vec<BotEvent>, String> {
            Err(unused())
        }

        async fn list_soul_revisions(
            &self,
            _bot_id: &str,
            _limit: usize,
        ) -> Result<Vec<ProfileRevision>, String> {
            Err(unused())
        }

        async fn get_kill_switch(&self) -> Result<KillSwitchState, String> {
            Err(unused())
        }

        async fn set_kill_switch(
            &self,
            _active: bool,
            _reason: Option<&str>,
            _actor: &str,
        ) -> Result<KillSwitchState, String> {
            Err(unused())
        }

        async fn get_model_config(
            &self,
            _bot_name: &str,
        ) -> Result<Option<BotModelConfig>, String> {
            Err(unused())
        }

        async fn set_model_config(
            &self,
            _config: BotModelConfig,
        ) -> Result<BotModelConfig, String> {
            Err(unused())
        }

        async fn clear_model_config(&self, _bot_name: &str) -> Result<bool, String> {
            Err(unused())
        }

        async fn list_routines(&self, _bot_name: &str) -> Result<Vec<BotRoutine>, String> {
            Err(unused())
        }

        async fn insert_routine(&self, _row: BotRoutineRow) -> Result<BotRoutine, String> {
            Err(unused())
        }

        async fn list_bot_settings(&self, _bot_name: &str) -> Result<Vec<BotSettingsRow>, String> {
            Err(unused())
        }

        async fn get_bot_setting(
            &self,
            _bot_name: &str,
            _section: &str,
        ) -> Result<Option<BotSettingsRow>, String> {
            Err(unused())
        }

        async fn put_bot_setting(
            &self,
            _bot_name: &str,
            _bot_id: &str,
            _section: &str,
            _value: &serde_json::Value,
            _expected_version: Option<i64>,
        ) -> Result<BotSettingsRow, String> {
            Err(unused())
        }

        async fn list_roster(&self) -> Result<Vec<BotRosterRow>, String> {
            Err(unused())
        }

        async fn get_roster(&self, _bot_name: &str) -> Result<Option<BotRosterRow>, String> {
            Err(unused())
        }

        async fn upsert_roster(&self, _row: &BotRosterRow) -> Result<(), String> {
            Err(unused())
        }

        async fn set_default_roster(&self, _bot_name: &str) -> Result<(), String> {
            Err(unused())
        }

        async fn list_sections(&self) -> Result<Vec<BotSectionRow>, String> {
            Err(unused())
        }

        async fn upsert_section(&self, _row: &BotSectionRow) -> Result<(), String> {
            Err(unused())
        }

        async fn delete_section(&self, _id: &str) -> Result<bool, String> {
            Err(unused())
        }
    }

    /// A miss is a 404 only because the lookup answered `None`; a store
    /// failure keeps its 500 and its context even when the text says
    /// "not found" - the outcome classifies, never the message.
    #[test]
    fn a_typed_miss_is_404_and_a_store_failure_naming_not_found_stays_500() {
        let unknown = resolved_bot(Ok(None), "ghost").unwrap_err();
        assert!(
            matches!(&unknown, BotRouteError::NotFound(message) if message.contains("ghost")),
            "the miss names the bot"
        );

        let failure = resolved_bot(
            Err("the message store is unavailable: table not found".to_string()),
            "ghost",
        )
        .unwrap_err();
        assert!(
            matches!(failure, BotRouteError::Internal(_)),
            "a store failure must never be masked as a miss"
        );
    }

    #[tokio::test]
    async fn an_unknown_bot_is_404_on_every_id_route() {
        let state = RouteRepository::default().state();
        let id = "ghost".to_string();

        let patch = patch_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(BotPatch::default()),
        )
        .await;
        assert_eq!(patch.status(), StatusCode::NOT_FOUND, "patch");

        let transition = transition_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(TransitionRequest {
                target_state: "archived".to_string(),
                reason: None,
            }),
        )
        .await;
        assert_eq!(transition.status(), StatusCode::NOT_FOUND, "transition");

        let pause = pause_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(PauseRequest {
                reason: Some("maintenance".to_string()),
            }),
        )
        .await;
        assert_eq!(pause.status(), StatusCode::NOT_FOUND, "pause");

        let resume = resume_bot(State(state.clone()), caller(), Path(id.clone())).await;
        assert_eq!(resume.status(), StatusCode::NOT_FOUND, "resume");

        let archive = archive_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(PauseRequest { reason: None }),
        )
        .await;
        assert_eq!(archive.status(), StatusCode::NOT_FOUND, "archive");

        let heartbeat = heartbeat_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(BotHeartbeatRequest {
                task_id: None,
                details: None,
            }),
        )
        .await;
        assert_eq!(heartbeat.status(), StatusCode::NOT_FOUND, "heartbeat");

        let delete = delete_bot(State(state), caller(), Path(id)).await;
        assert_eq!(delete.status(), StatusCode::NOT_FOUND, "delete");
    }

    #[tokio::test]
    async fn a_store_failure_is_500_not_400() {
        let repository = RouteRepository {
            fail_mutations: true,
            ..Default::default()
        };
        let state = repository.state();
        let id = "ops".to_string();

        let patch = patch_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(BotPatch::default()),
        )
        .await;
        assert_eq!(patch.status(), StatusCode::INTERNAL_SERVER_ERROR, "patch");

        let transition = transition_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(TransitionRequest {
                target_state: "archived".to_string(),
                reason: None,
            }),
        )
        .await;
        assert_eq!(
            transition.status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "transition"
        );

        let pause = pause_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(PauseRequest { reason: None }),
        )
        .await;
        assert_eq!(pause.status(), StatusCode::INTERNAL_SERVER_ERROR, "pause");

        let resume = resume_bot(State(state.clone()), caller(), Path(id.clone())).await;
        assert_eq!(resume.status(), StatusCode::INTERNAL_SERVER_ERROR, "resume");

        let archive = archive_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(PauseRequest { reason: None }),
        )
        .await;
        assert_eq!(
            archive.status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "archive"
        );

        let heartbeat = heartbeat_bot(
            State(state.clone()),
            caller(),
            Path(id.clone()),
            Json(BotHeartbeatRequest {
                task_id: None,
                details: None,
            }),
        )
        .await;
        assert_eq!(
            heartbeat.status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "heartbeat"
        );

        let delete = delete_bot(State(state.clone()), caller(), Path(id)).await;
        assert_eq!(delete.status(), StatusCode::INTERNAL_SERVER_ERROR, "delete");

        let create = create_bot(
            State(state),
            caller(),
            Json(NewBot {
                name: "newbot".to_string(),
                role: "general".to_string(),
                actor: "test-caller".to_string(),
                ..NewBot::default()
            }),
        )
        .await;
        assert_eq!(create.status(), StatusCode::INTERNAL_SERVER_ERROR, "create");
    }

    #[tokio::test]
    async fn bad_input_is_400_before_the_store() {
        let state = RouteRepository::default().state();

        let blank = create_bot(
            State(state.clone()),
            caller(),
            Json(NewBot {
                name: "   ".to_string(),
                role: "general".to_string(),
                actor: "test-caller".to_string(),
                ..NewBot::default()
            }),
        )
        .await;
        assert_eq!(blank.status(), StatusCode::BAD_REQUEST, "blank name");

        let duplicate = create_bot(
            State(state.clone()),
            caller(),
            Json(NewBot {
                name: "ops".to_string(),
                role: "general".to_string(),
                actor: "test-caller".to_string(),
                ..NewBot::default()
            }),
        )
        .await;
        assert_eq!(
            duplicate.status(),
            StatusCode::BAD_REQUEST,
            "a duplicate name is the caller's mistake"
        );

        let unlimited = patch_bot(
            State(state.clone()),
            caller(),
            Path("ops".to_string()),
            Json(BotPatch {
                budget: Some(phoenix_core::Budget::default()),
                ..BotPatch::default()
            }),
        )
        .await;
        assert_eq!(
            unlimited.status(),
            StatusCode::BAD_REQUEST,
            "an unlimited budget is refused"
        );

        let unreachable = transition_bot(
            State(state.clone()),
            caller(),
            Path("ops".to_string()),
            Json(TransitionRequest {
                target_state: "sleeping".to_string(),
                reason: None,
            }),
        )
        .await;
        assert_eq!(
            unreachable.status(),
            StatusCode::BAD_REQUEST,
            "an active bot cannot be put to sleep"
        );

        let blank_reason = pause_bot(
            State(state.clone()),
            caller(),
            Path("ops".to_string()),
            Json(PauseRequest {
                reason: Some("   ".to_string()),
            }),
        )
        .await;
        assert_eq!(
            blank_reason.status(),
            StatusCode::BAD_REQUEST,
            "a blank reason is refused"
        );
    }

    #[tokio::test]
    async fn an_accepted_mutation_is_200() {
        let state = RouteRepository::default().state();

        let resumed = resume_bot(State(state.clone()), caller(), Path("ops".to_string())).await;
        assert_eq!(resumed.status(), StatusCode::OK);

        // An id resolves to the same bot as its name.
        let deleted = delete_bot(State(state), caller(), Path("bot_ops".to_string())).await;
        assert_eq!(deleted.status(), StatusCode::OK);
    }
}
