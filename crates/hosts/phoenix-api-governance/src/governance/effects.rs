use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_storage_surrealdb::effects::{EffectVerdict, SideEffect};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/side-effects", get(list_side_effects))
        .route("/api/side-effects/summary", get(side_effect_summary))
        .route(
            "/api/side-effects/{id}/reconcile",
            post(reconcile_side_effect),
        )
}

#[derive(Debug, Deserialize)]
pub struct EffectQuery {
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct ReconcileRequest {
    pub verdict: String,
    #[serde(default)]
    pub note: Option<String>,
}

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
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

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
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn reconcile_side_effect(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ReconcileRequest>,
) -> Response {
    let Some(verdict) = EffectVerdict::parse(&body.verdict) else {
        return phoenix_api_kernel::api_error(
            StatusCode::BAD_REQUEST,
            "the verdict must be ok, failed or unknown",
        );
    };
    if let Some(note) = &body.note {
        if note.len() > 2_000 {
            return phoenix_api_kernel::api_error(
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
        Ok(None) => phoenix_api_kernel::api_error(
            StatusCode::NOT_FOUND,
            "no effect with that identifier is waiting for a verdict",
        ),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}
