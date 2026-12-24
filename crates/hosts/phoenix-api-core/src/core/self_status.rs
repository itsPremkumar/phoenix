use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_storage_surrealdb::ScorecardRepository;
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/self/status", get(self_status))
        .route(
            "/api/threads/{thread_id}/scorecards",
            get(list_thread_scorecards),
        )
}

#[derive(Debug, Deserialize)]
pub struct StatusQuery {
    #[serde(default)]
    pub window: Option<usize>,
}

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
                    return phoenix_api_kernel::api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &error.public_message(),
                    );
                }
            };
            let recent = match repository.recent_scorecards(5).await {
                Ok(recent) => recent,
                Err(error) => {
                    return phoenix_api_kernel::api_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        &error.public_message(),
                    );
                }
            };
            (efficacy, recent)
        }
        None => (
            phoenix_storage_surrealdb::ScorecardAverages::default(),
            Vec::new(),
        ),
    };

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

    let pending_proposals = if state.memory_plugin_available {
        match state.memory.pending_proposals().await {
            Ok(proposals) => proposals,
            Err(error) => {
                return phoenix_api_kernel::api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &error.public_message(),
                );
            }
        }
    } else {
        Vec::new()
    };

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
        "memory_available": state.memory_plugin_available,
        "learning": {
            "background_review_enabled": learning.background_review_enabled,
            "scorecards_enabled": learning.scorecards_enabled,
            "curator_enabled": learning.curator_enabled,
            "staged_memory_proposals": pending_proposals.len(),
        },
    }))
    .into_response()
}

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
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

use phoenix_security::identity::Principal;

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
