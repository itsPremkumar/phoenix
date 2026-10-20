//! The side-effect journal routes.
//!
//! The journal records what the runtime did that it cannot take back. A call that was in
//! flight when the process stopped is `unknown`: it may or may not have taken effect, so a
//! human records a verdict for it. An unknown effect is never retried automatically.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_storage::effects::{EffectVerdict, SideEffect};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The side-effect routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/side-effects", get(list_side_effects))
        .route("/api/side-effects/summary", get(side_effect_summary))
        .route("/api/side-effects/{id}/reconcile", post(reconcile_side_effect))
}

/// The query for the side-effect list.
#[derive(Debug, Deserialize)]
pub struct EffectQuery {
    /// The maximum number of effects to return.
    limit: Option<usize>,
}

/// The body of a reconciliation.
#[derive(Debug, Deserialize)]
pub struct ReconcileRequest {
    /// The verdict: `ok`, `failed` or `unknown`.
    pub verdict: String,
    /// The note that explains the verdict.
    #[serde(default)]
    pub note: Option<String>,
}

/// The JSON shape of one effect.
fn effect_json(effect: &SideEffect) -> serde_json::Value {
    json!({
        "id": effect.id,
        "run_id": effect.run_id,
        "thread_id": effect.thread_id,
        "call_id": effect.call_id,
        "tool": effect.tool,
        "level": effect.level,
        "status": effect.status,
        "verdict": effect.verdict,
        "verdict_note": effect.verdict_note,
        "payload_digest": effect.payload_digest,
        "created_at": effect.created_at,
        "accounted_at": effect.accounted_at,
        "reconciled_at": effect.reconciled_at,
    })
}

/// The effects that are not accounted for.
async fn list_side_effects(
    State(state): State<AppState>,
    Query(query): Query<EffectQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state.store.list_unaccounted_side_effects(limit).await {
        Ok(effects) => Json(json!({
            "data": effects.iter().map(effect_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

/// The summary of the journal: the counts by status and level, and the age of the oldest
/// effect that is not accounted for.
async fn side_effect_summary(State(state): State<AppState>) -> Response {
    match state.store.side_effect_summary().await {
        Ok(summary) => Json(json!({
            "by_status": summary
                .by_status
                .iter()
                .map(|(status, count)| json!({"status": status, "count": count}))
                .collect::<Vec<_>>(),
            "by_level": summary
                .by_level
                .iter()
                .map(|(level, count)| json!({"level": level, "count": count}))
                .collect::<Vec<_>>(),
            "unaccounted": summary.unaccounted,
            "oldest_unaccounted_seconds": summary.oldest_unaccounted_seconds,
        }))
        .into_response(),
        Err(error) => crate::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

/// Record a verdict for an effect.
async fn reconcile_side_effect(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ReconcileRequest>,
) -> Response {
    let Some(verdict) = EffectVerdict::parse(&body.verdict) else {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "the verdict must be ok, failed or unknown",
        );
    };
    if let Some(note) = &body.note {
        if note.len() > 2_000 {
            return crate::api_error(
                StatusCode::BAD_REQUEST,
                "the verdict note must be at most 2000 bytes",
            );
        }
    }
    match state
        .store
        .reconcile_side_effect(&id, verdict, body.note.as_deref())
        .await
    {
        Ok(Some(effect)) => Json(effect_json(&effect)).into_response(),
        Ok(None) => crate::api_error(
            StatusCode::NOT_FOUND,
            "no effect with that identifier is waiting for a verdict",
        ),
        Err(error) => crate::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}
