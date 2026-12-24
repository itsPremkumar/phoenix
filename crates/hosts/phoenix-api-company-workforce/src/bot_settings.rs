//! Per-bot settings HTTP surface.
//!
//! The behavior is owned by the `phoenix-bot` plugin's [`BotService`]: section
//! validation, secret redaction, versioning and optimistic concurrency all live
//! there. This module is only the host adapter that serves that service at the
//! `/api/bots` paths `frontend/src/lib/bot-settings.ts` calls, so the frontend
//! reaches the same implementation as the plugin's own
//! `/api/plugins/phoenix.bot.core/v1` surface. It resolves the caller's owner
//! scope, builds the scoped service and maps the service's typed failures onto
//! HTTP statuses - it never re-implements a settings rule.

use axum::{
    extract::{rejection::JsonRejection, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use phoenix_bot::services::{
    BotLogLine, BotService, BotSettingView, BotSettingsError, BotSettingsIndex,
    DEFAULT_BOT_LOG_LINES,
};
use phoenix_bot::SurrealBotStore;
use phoenix_security::identity::Principal;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::{api_error, memory_owner_for_principal, AppState};

/// Every section the settings contract names, re-exported from the plugin's
/// canonical list (kept in step with `frontend/src/lib/bot-settings.ts`).
pub use phoenix_bot::services::BOT_SETTING_SECTIONS;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/bots/{bot_id}/settings", get(list_bot_settings))
        .route(
            "/api/bots/{bot_id}/settings/{section}",
            get(get_bot_setting).put(put_bot_setting),
        )
        .route("/api/bots/{bot_id}/logs", get(list_bot_logs))
}

/// The plugin service over this caller's owner-scoped repositories.
///
/// Owner scoping is the repository's: both the bot lookup and the settings
/// store are scoped to the principal's owner, so the service can never read or
/// write another owner's bot.
fn bot_service(state: &AppState, principal: &Principal) -> Arc<BotService> {
    let owner = memory_owner_for_principal(principal);
    let repository = Arc::new(
        SurrealBotStore::new(state.bots().scoped_to(&owner))
            .with_config(state.bot_config().scoped_to(&owner)),
    );
    Arc::new(BotService::new(repository))
}

/// The plugin's typed failure, mapped onto the HTTP statuses the frontend
/// contract names: unknown bot/section 404, invalid value 400, stale version
/// 409, repository failure 500.
fn settings_error(error: BotSettingsError) -> Response {
    match error {
        BotSettingsError::BotNotFound => api_error(StatusCode::NOT_FOUND, "bot not found"),
        BotSettingsError::UnknownSection(section) => api_error(
            StatusCode::NOT_FOUND,
            format!("unknown bot settings section `{section}`"),
        ),
        BotSettingsError::InvalidValue(message) => api_error(StatusCode::BAD_REQUEST, message),
        BotSettingsError::Conflict(message) => api_error(StatusCode::CONFLICT, message),
        BotSettingsError::Storage(message) => {
            api_error(StatusCode::INTERNAL_SERVER_ERROR, message)
        }
    }
}

fn index_json(index: BotSettingsIndex) -> Value {
    json!({ "sections": index.sections })
}

fn setting_json(setting: BotSettingView) -> Value {
    json!({
        "section": setting.section,
        "value": setting.value,
        "version": setting.version,
        "updated_at": setting.updated_at,
    })
}

async fn list_bot_settings(
    State(state): State<AppState>,
    principal: Principal,
    Path(reference): Path<String>,
) -> Response {
    match bot_service(&state, &principal)
        .list_bot_settings(&reference)
        .await
    {
        Ok(index) => Json(index_json(index)).into_response(),
        Err(error) => settings_error(error),
    }
}

async fn get_bot_setting(
    State(state): State<AppState>,
    principal: Principal,
    Path((reference, section)): Path<(String, String)>,
) -> Response {
    match bot_service(&state, &principal)
        .get_bot_setting(&reference, &section)
        .await
    {
        Ok(setting) => Json(setting_json(setting)).into_response(),
        Err(error) => settings_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PutBotSettingRequest {
    value: Value,
    #[serde(default)]
    expected_version: Option<i64>,
}

async fn put_bot_setting(
    State(state): State<AppState>,
    principal: Principal,
    Path((reference, section)): Path<(String, String)>,
    payload: Result<Json<PutBotSettingRequest>, JsonRejection>,
) -> Response {
    let Json(input) = match payload {
        Ok(payload) => payload,
        // The rejection's own text can echo the submitted value, so the answer
        // states the expected shape without repeating anything the body held.
        Err(_) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "the settings body must be a JSON object with a `value` field and an optional integer `expected_version`",
            )
        }
    };
    match bot_service(&state, &principal)
        .put_bot_setting(&reference, &section, input.value, input.expected_version)
        .await
    {
        Ok(setting) => Json(setting_json(setting)).into_response(),
        Err(error) => settings_error(error),
    }
}

#[derive(Debug, Deserialize)]
struct BotLogQuery {
    limit: Option<usize>,
}

/// The per-bot log page the frontend reader (`frontend/src/lib/bot-logs.ts`)
/// consumes. Contract decisions, pinned by `bot_logs_integration`:
///
/// - Lines are the bot's stored events projected by
///   [`BotLogLine::from_event`]: no `level` is reported (events carry none,
///   so the reader shows `unknown` rather than a level guessed from `kind`),
///   `component` is the constant `bot.events`, and `at` is RFC3339.
/// - Ordering is newest-first, matching `/events`.
/// - `level`/`component` query parameters are accepted and ignored: the
///   panel applies those filters client-side over the returned page. Only
///   `limit` bounds the page server-side.
/// - There is no pagination: `next_cursor` is always `null`.
/// - An unknown or foreign bot answers the same typed 404 as an absent
///   route, so the response never reveals another caller's bot; a known
///   owned bot never 404s. Callers reach this handler only through the
///   host auth middleware, which refuses unauthenticated principals.
async fn list_bot_logs(
    State(state): State<AppState>,
    principal: Principal,
    Path(reference): Path<String>,
    Query(query): Query<BotLogQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(DEFAULT_BOT_LOG_LINES);
    match bot_service(&state, &principal)
        .list_bot_logs(&reference, limit)
        .await
    {
        Ok(events) => {
            let lines: Vec<BotLogLine> = events.iter().map(BotLogLine::from_event).collect();
            Json(json!({ "lines": lines, "next_cursor": null })).into_response()
        }
        Err(error) => settings_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_errors_map_to_the_contract_statuses() {
        let cases = [
            (BotSettingsError::BotNotFound, StatusCode::NOT_FOUND),
            (
                BotSettingsError::UnknownSection("nope".into()),
                StatusCode::NOT_FOUND,
            ),
            (
                BotSettingsError::InvalidValue("bad".into()),
                StatusCode::BAD_REQUEST,
            ),
            (
                BotSettingsError::Conflict("stale".into()),
                StatusCode::CONFLICT,
            ),
            (
                BotSettingsError::Storage("down".into()),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(settings_error(error).status(), expected);
        }
    }

    #[test]
    fn the_section_contract_is_the_plugin_list() {
        assert_eq!(BOT_SETTING_SECTIONS.len(), 9);
        assert_eq!(BOT_SETTING_SECTIONS[0], "general");
        assert_eq!(BOT_SETTING_SECTIONS[8], "safety");
    }
}
