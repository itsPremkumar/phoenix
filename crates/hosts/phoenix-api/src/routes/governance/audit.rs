use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use phoenix_core::AuditKind;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/audit", get(list))
        .route("/api/audit/{id}", get(show))
}

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    #[serde(default)]
    pub after: Option<i64>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub recent: Option<bool>,
}

async fn list(State(state): State<AppState>, Query(query): Query<AuditQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 1000);
    let kind = query.kind.as_deref().and_then(AuditKind::parse);
    let audit = state.audit_events();
    let rows = if query.recent.unwrap_or(false) {
        audit.list_recent(limit).await
    } else {
        audit
            .list_after(query.after.unwrap_or(0), limit, kind)
            .await
    };
    let rows = match rows {
        Ok(rows) => rows,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    let cursor = rows.last().map(|row| row.seq).unwrap_or(0);
    let latest = match audit.latest_cursor().await {
        Ok(latest) => latest,
        Err(error) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    };
    Json(json!({
        "data": rows.iter().map(audit_json).collect::<Vec<_>>(),
        "cursor": cursor,
        "latest": latest,
        "schema_version": phoenix_core::AUDIT_SCHEMA_VERSION,
    }))
    .into_response()
}

async fn show(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.audit_events().get(&id).await {
        Ok(Some(row)) => Json(audit_json(&row)).into_response(),
        Ok(None) => api_error(StatusCode::NOT_FOUND, "audit event not found"),
        Err(error) => api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

fn audit_json(row: &phoenix_storage_surrealdb::AuditRow) -> Value {
    json!({
        "seq": row.seq,
        "id": row.id,
        "at": row.at,
        "kind": row.kind,
        "outcome": row.outcome,
        "action": row.action,
        "actor": row.actor,
        "actor_id": row.actor_id,
        "agent_id": row.agent_id,
        "session_id": row.session_id,
        "run_id": row.run_id,
        "tool_name": row.tool_name,
        "tool_call_id": row.tool_call_id,
        "summary": row.summary,
        "source_id": row.source_id,
        "source_sequence": row.source_sequence,
    })
}

fn api_error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}
