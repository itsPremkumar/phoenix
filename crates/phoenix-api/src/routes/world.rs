//! The world routes.
//!
//! `/api/world` is how the outside looks from this system's seat: the beliefs it
//! currently holds about the world it operates in, the surest first, with the
//! ones whose own evidence argues with them kept visible rather than folded in.
//! A belief is an estimate, not a fact: the surface says so, because a surface
//! that presented an estimate as a map would be a lie with a font.

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_storage_surrealdb::epistemic::BeliefRow;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{AppState, ScopedAppState};

/// The world routes.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/world", get(world))
}

/// The query for the world snapshot.
#[derive(Debug, Deserialize)]
pub struct WorldQuery {
    /// The maximum number of beliefs to return.
    limit: Option<usize>,
}

/// The JSON shape of one belief.
fn belief_json(belief: &BeliefRow) -> Value {
    json!({
        "id": belief.id,
        "scope": belief.scope,
        "agent_id": belief.agent_id,
        "proposition": belief.proposition,
        "subject": belief.subject,
        "confidence": belief.confidence,
        "status": belief.status,
        "evidence": belief.evidence,
        "contra_evidence": belief.contra_evidence,
        "reason": belief.reason,
        "created_at": belief.created_at,
        "updated_at": belief.updated_at,
        "revised_at": belief.revised_at,
    })
}

/// The world picture: the held beliefs, the contested ones that disagree with
/// them, and the counts, across every scope.
async fn world(ScopedAppState(state): ScopedAppState, Query(query): Query<WorldQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state.memory.repository().list_all_beliefs(limit).await {
        Ok(beliefs) => {
            let held: Vec<&BeliefRow> = beliefs
                .iter()
                .filter(|belief| belief.status == "held")
                .collect();
            let contested: Vec<&BeliefRow> = beliefs
                .iter()
                .filter(|belief| belief.status == "contested")
                .collect();
            let retracted = beliefs
                .iter()
                .filter(|bel| bel.status == "retracted")
                .count();
            let counts = json!({
                "held": held.len(),
                "contested": contested.len(),
                "retracted": retracted,
            });
            Json(json!({
                "generated_at": chrono::Utc::now().to_rfc3339(),
                "beliefs": {
                    "held": held.into_iter().map(belief_json).collect::<Vec<_>>(),
                    "contested": contested.into_iter().map(belief_json).collect::<Vec<_>>(),
                    "retracted_count": retracted,
                },
                "counts": counts,
                "note": "A belief is this system's current estimate, never a fact: the evidence that supports and contradicts each one is in the row. A retracted belief is read by its id only.",
            }))
            .into_response()
        }
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}
