//! Agent roster and section HTTP surface.
//!
//! The behavior is owned by the `phoenix-bot` plugin's [`BotService`]: the
//! roster snapshot, section lifecycle and owner scoping all live there. This
//! module is only the host adapter that serves that service at the
//! `/api/bots/roster`, `/api/bots/{bot_id}/roster` and `/api/bot-sections`
//! paths `frontend/src/lib/agent-roster.ts` calls, so the frontend reaches the
//! same implementation as the plugin's own
//! `/api/plugins/phoenix.bot.core/v1` surface. It resolves the caller's owner
//! scope, builds the scoped service and maps the service's failures onto HTTP
//! statuses - it never re-implements a roster rule.
//!
//! `GET /api/bots/roster` also keeps the legacy `{ bots, count }` fields that
//! `frontend/src/lib/bots.ts::fetchBotRoster` reads, projected from the same
//! owner-scoped repositories. The roster snapshot is authoritative; the
//! legacy array is compatibility output, and its activity fields are never
//! invented when a read fails.

use axum::{
    extract::{rejection::JsonRejection, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch},
    Json, Router,
};
use phoenix_bot::services::{
    BotService, RosterAgent, RosterPatch, RosterSnapshot, SectionView, ROSTER_BOT_NOT_FOUND,
    ROSTER_SECTION_NAME_BLANK, ROSTER_SECTION_NAME_TAKEN, ROSTER_SECTION_NOT_FOUND,
};
use phoenix_bot::SurrealBotStore;
use phoenix_security::identity::Principal;
use phoenix_storage_surrealdb::{
    repositories::bot_roster_repository::SurrealBotRosterRepository, BotRow, SurrealCoreStore,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::{api_error, memory_owner_for_principal, AppState};

/// How many bots the legacy roster projection covers: the old handler read the
/// whole fleet, and the canonical roster uses the same workspace-wide limit.
const LEGACY_ROSTER_BOT_LIMIT: usize = 1000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/bots/roster", get(get_roster))
        .route("/api/bots/{bot_id}/roster", patch(patch_roster))
        .route("/api/bot-sections", get(list_sections).post(create_section))
        .route(
            "/api/bot-sections/{section_id}",
            patch(update_section).delete(delete_section),
        )
}

/// The plugin service over this caller's owner-scoped repositories.
///
/// Owner scoping is the repositories': bots, settings and roster rows are all
/// scoped to the principal's owner, so the service can never read or write
/// another owner's roster. The service is built per request from the caller's
/// `Principal`, never shared as a singleton.
fn bot_service(state: &AppState, principal: &Principal) -> Arc<BotService> {
    let owner = memory_owner_for_principal(principal);
    let roster = Arc::new(SurrealBotRosterRepository::new(
        SurrealCoreStore::new(state.store.repositories().engine.clone()),
        owner.clone(),
    ));
    let repository = Arc::new(
        SurrealBotStore::new(state.bots().scoped_to(&owner))
            .with_config(state.bot_config().scoped_to(&owner))
            .with_roster(roster),
    );
    Arc::new(BotService::new(repository))
}

/// Map a roster failure onto the contract statuses: unknown rows are 404,
/// caller mistakes are 400, and everything else is the repository's reason at
/// 502. Matching the plugin's stable failure texts exactly keeps a storage
/// error that happens to mention "not found" from being reported as a 404.
fn roster_error(error: String) -> Response {
    let status = if error == ROSTER_BOT_NOT_FOUND || error == ROSTER_SECTION_NOT_FOUND {
        StatusCode::NOT_FOUND
    } else if error == ROSTER_SECTION_NAME_BLANK || error == ROSTER_SECTION_NAME_TAKEN {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::BAD_GATEWAY
    };
    api_error(status, error)
}

fn malformed_body(detail: &str) -> Response {
    api_error(StatusCode::BAD_REQUEST, detail)
}

/// The canonical snapshot plus the legacy fields the old handler returned.
fn roster_json(snapshot: RosterSnapshot, legacy: Vec<Value>) -> Value {
    let count = legacy.len();
    json!({
        "agents": snapshot.agents,
        "sections": snapshot.sections,
        "hidden_count": snapshot.hidden_count,
        "read_at": snapshot.read_at,
        "bots": legacy,
        "count": count,
    })
}

/// The legacy `bots` rows, projected from the owner-scoped profile and message
/// repositories. Every bot in the snapshot is looked up; a bot whose profile
/// the list omits is skipped rather than rendered with invented fields. Any
/// repository failure fails the request - the projection never falls back to
/// an empty or partial fleet.
async fn legacy_bot_rows(
    state: &AppState,
    principal: &Principal,
    agents: &[RosterAgent],
) -> Result<Vec<Value>, String> {
    let owner = memory_owner_for_principal(principal);
    let bots = state.bots().scoped_to(&owner);
    let profiles = bots
        .list_bots(None, None, LEGACY_ROSTER_BOT_LIMIT)
        .await
        .map_err(|error| error.to_string())?;
    let by_name: BTreeMap<&str, &BotRow> = profiles
        .iter()
        .map(|bot| (bot.name.as_str(), bot))
        .collect();
    let messages = state.agent_messages().scoped_to(&owner);
    let mut rows = Vec::with_capacity(agents.len());
    for agent in agents {
        let Some(bot) = by_name.get(agent.name.as_str()) else {
            continue;
        };
        let last_message = match messages.bot_inbox(&bot.id, false, 1).await {
            Ok(inbox) => inbox.into_iter().next().map(|message| {
                json!({
                    "from": message.from_bot,
                    "snippet": message.content.chars().take(160).collect::<String>(),
                    "at": message.created_at,
                })
            }),
            Err(error) => return Err(format!("the bot inbox could not be read: {error}")),
        };
        let unread = bots
            .bot_inbox_unread_count(&bot.id)
            .await
            .map_err(|error| error.to_string())?;
        rows.push(json!({
            "id": bot.id,
            "name": bot.name,
            "display_name": bot.display_name,
            "role": bot.role,
            "department": bot.department,
            "state": bot.state,
            "last_heartbeat_at": bot.last_heartbeat_at,
            "last_message": last_message,
            "unread": unread,
        }));
    }
    Ok(rows)
}

async fn get_roster(State(state): State<AppState>, principal: Principal) -> Response {
    let snapshot = match bot_service(&state, &principal).list_roster().await {
        Ok(snapshot) => snapshot,
        Err(error) => return roster_error(error),
    };
    let legacy = match legacy_bot_rows(&state, &principal, &snapshot.agents).await {
        Ok(rows) => rows,
        Err(error) => return roster_error(error),
    };
    Json(roster_json(snapshot, legacy)).into_response()
}

async fn patch_roster(
    State(state): State<AppState>,
    principal: Principal,
    Path(bot_id): Path<String>,
    payload: Result<Json<RosterPatch>, JsonRejection>,
) -> Response {
    let Json(input) = match payload {
        Ok(payload) => payload,
        Err(_) => {
            return malformed_body(
                "the roster body must be a JSON object with optional `section_id`, `hidden`, `pinned`, `sort_order` and `is_default` fields",
            )
        }
    };
    match bot_service(&state, &principal)
        .patch_roster(&bot_id, input)
        .await
    {
        Ok(row) => Json(RosterAgent::from_row(&row)).into_response(),
        Err(error) => roster_error(error),
    }
}

async fn list_sections(State(state): State<AppState>, principal: Principal) -> Response {
    match bot_service(&state, &principal).list_sections().await {
        Ok(sections) => {
            let views: Vec<SectionView> = sections.into_iter().map(SectionView::from).collect();
            Json(views).into_response()
        }
        Err(error) => roster_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateSectionRequest {
    name: String,
}

async fn create_section(
    State(state): State<AppState>,
    principal: Principal,
    payload: Result<Json<CreateSectionRequest>, JsonRejection>,
) -> Response {
    let Json(input) = match payload {
        Ok(payload) => payload,
        Err(_) => {
            return malformed_body("the section body must be a JSON object with a `name` field")
        }
    };
    if input.name.trim().is_empty() {
        return malformed_body(ROSTER_SECTION_NAME_BLANK);
    }
    match bot_service(&state, &principal)
        .create_section(&input.name)
        .await
    {
        Ok(row) => Json(SectionView::from(row)).into_response(),
        Err(error) => roster_error(error),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateSectionRequest {
    name: Option<String>,
    sort_order: Option<i64>,
}

async fn update_section(
    State(state): State<AppState>,
    principal: Principal,
    Path(section_id): Path<String>,
    payload: Result<Json<UpdateSectionRequest>, JsonRejection>,
) -> Response {
    let Json(input) = match payload {
        Ok(payload) => payload,
        Err(_) => {
            return malformed_body(
                "the section body must be a JSON object with an optional `name` and `sort_order`",
            )
        }
    };
    if input
        .name
        .as_deref()
        .is_some_and(|name| name.trim().is_empty())
    {
        return malformed_body(ROSTER_SECTION_NAME_BLANK);
    }
    match bot_service(&state, &principal)
        .update_section(&section_id, input.name.as_deref(), input.sort_order)
        .await
    {
        Ok(row) => Json(SectionView::from(row)).into_response(),
        Err(error) => roster_error(error),
    }
}

async fn delete_section(
    State(state): State<AppState>,
    principal: Principal,
    Path(section_id): Path<String>,
) -> Response {
    match bot_service(&state, &principal)
        .delete_section(&section_id)
        .await
    {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, ROSTER_SECTION_NOT_FOUND),
        Err(error) => roster_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roster_errors_map_to_the_contract_statuses() {
        let cases = [
            (ROSTER_BOT_NOT_FOUND.to_string(), StatusCode::NOT_FOUND),
            (ROSTER_SECTION_NOT_FOUND.to_string(), StatusCode::NOT_FOUND),
            (
                ROSTER_SECTION_NAME_BLANK.to_string(),
                StatusCode::BAD_REQUEST,
            ),
            (
                ROSTER_SECTION_NAME_TAKEN.to_string(),
                StatusCode::BAD_REQUEST,
            ),
            (
                "the roster store is unavailable".to_string(),
                StatusCode::BAD_GATEWAY,
            ),
            (
                "a storage error that mentions bot not found".to_string(),
                StatusCode::BAD_GATEWAY,
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(roster_error(error).status(), expected);
        }
    }

    #[test]
    fn the_roster_answer_carries_the_snapshot_and_the_legacy_rows() {
        let snapshot = RosterSnapshot {
            agents: vec![RosterAgent {
                name: "ops".into(),
                section_id: Some("s1".into()),
                hidden: true,
                pinned: false,
                sort_order: 2,
                is_default: false,
            }],
            sections: vec![SectionView {
                id: "s1".into(),
                name: "Team".into(),
                sort_order: 1,
            }],
            hidden_count: 1,
            read_at: "2026-12-10T09:00:00Z".into(),
        };
        let body = roster_json(
            snapshot,
            vec![json!({"id": "bot_ops", "name": "ops", "last_message": null, "unread": 0})],
        );

        assert_eq!(body["agents"][0]["name"], "ops");
        assert_eq!(body["agents"][0]["hidden"], true);
        assert_eq!(body["agents"][0]["section_id"], "s1");
        assert_eq!(body["sections"][0]["id"], "s1");
        assert_eq!(body["hidden_count"], 1);
        assert_eq!(body["read_at"], "2026-12-10T09:00:00Z");
        assert_eq!(body["bots"][0]["id"], "bot_ops");
        assert_eq!(body["bots"][0]["name"], "ops");
        assert_eq!(body["count"], 1);
    }
}
