//! The self-awareness surface: one route that answers "how is the agent
//! doing, and what is it doing about it?"
//!
//! Beyond Hermes, which has no aggregate self-view at all — its telemetry is
//! scattered across JSON sidecars (`skill_usage`, curator state) and its
//! review fork keeps no verdict history. Phoenix composes the picture from
//! the durable stores: the turn scorecards' rolling efficacy, the learning
//! flags, the staged memory proposals awaiting an operator, the delegation
//! backend picture, and the active goal loops.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_agent::delegation;
use phoenix_storage::ScorecardRepository;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The self-awareness routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/self/status", get(self_status))
        .route(
            "/api/threads/{thread_id}/scorecards",
            get(list_thread_scorecards),
        )
}

/// The status window query.
#[derive(Debug, Deserialize)]
pub struct StatusQuery {
    /// How many recent turns the rolling efficacy covers (default 20).
    #[serde(default)]
    pub window: Option<usize>,
}

/// The aggregate self picture, scoped to the caller.
async fn self_status(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<StatusQuery>,
) -> Response {
    let window = query.window.unwrap_or(20).clamp(1, 200);
    let repository = scorecard_repository(&state, &principal);
    let (efficacy, recent) = match repository.as_ref() {
        Some(repository) => {
            let efficacy = match repository.average_scores(window).await {
                Ok(averages) => averages,
                Err(error) => {
                    return crate::api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &error.public_message(),
                    );
                }
            };
            let recent = repository.recent_scorecards(5).await.unwrap_or_default();
            (efficacy, recent)
        }
        None => (phoenix_storage::ScorecardAverages::default(), Vec::new()),
    };

    // The next-turn improvement the most recent scorecard proposed: the
    // live self-improvement cue, surfaced instead of buried in a table.
    let latest_improvement = recent
        .last()
        .filter(|scorecard| !scorecard.next_turn_improvement.is_empty())
        .map(|scorecard| {
            json!({
                "thread_id": scorecard.thread_id,
                "next_turn_improvement": scorecard.next_turn_improvement,
                "verdict": scorecard.verdict.as_str(),
            })
        })
        .unwrap_or(serde_json::Value::Null);

    // The staged memory proposals awaiting an operator decision.
    let pending_proposals = state.memory.pending_proposals().await.unwrap_or_default();

    // The delegation picture: which backend children route through.
    let switch = state.agent.delegation_switch();
    let configured = switch.current();
    let active = delegation::global_registry().backend_info(&configured);

    // The learning posture.
    let learning = &state.config.learning;

    Json(json!({
        "efficacy": {
            "window_turns": efficacy.turns,
            "goal_adherence": efficacy.goal_adherence,
            "tool_efficiency": efficacy.tool_efficiency,
            "verification_evidence": efficacy.verification_evidence,
            "effective_rate_bp": efficacy.effective_rate_bp,
        },
        "latest_improvement": latest_improvement,
        "recent_scorecards": recent,
        "learning": {
            "background_review_enabled": learning.background_review_enabled,
            "scorecards_enabled": learning.scorecards_enabled,
            "curator_enabled": learning.curator_enabled,
            "staged_memory_proposals": pending_proposals.len(),
        },
        "delegation": {
            "configured": configured,
            "available": active.available,
            "blocked_reason": if active.available { serde_json::Value::Null } else {
                serde_json::Value::String(active.reason)
            },
        },
    }))
    .into_response()
}

/// One thread's scorecards, oldest first.
async fn list_thread_scorecards(
    State(state): State<AppState>,
    principal: Principal,
    Path(thread_id): Path<String>,
    Query(query): Query<StatusQuery>,
) -> Response {
    let limit = query.window.unwrap_or(50).clamp(1, 500);
    let repository = scorecard_repository(&state, &principal);
    let Some(repository) = repository else {
        return Json(json!({ "data": [], "total": 0 })).into_response();
    };
    match repository.list_thread_scorecards(&thread_id, limit).await {
        Ok(scorecards) => Json(json!({
            "data": scorecards,
            "total": scorecards.len(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

use phoenix_identity::Principal;

/// The caller's scorecard view: the injected SurrealDB repository,
/// owner-scoped per request. Without one, the efficacy section reads empty —
/// scorecards record nowhere else, per the storage rule.
fn scorecard_repository(
    state: &AppState,
    principal: &Principal,
) -> Option<std::sync::Arc<dyn ScorecardRepository>> {
    let owner = principal.id.to_string();
    state
        .scorecard_repository
        .clone()
        .map(|repository| repository.scoped_to(&owner))
}
