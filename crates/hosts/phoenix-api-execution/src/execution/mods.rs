use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_orchestrator::mods as kernel;
use phoenix_orchestrator::mods::ModDecision;
use phoenix_storage_surrealdb::mods::{ModAuditEntry, ModHold, ModRule, HOLD_APPROVED, HOLD_HELD};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/mods", get(read_chain))
        .route("/api/mods/audit", get(read_audit))
        .route("/api/mods/holds", get(read_holds).post(create_hold))
        .route("/api/mods/holds/{id}/resolve", post(resolve_hold))
        .route("/api/mods/preview", post(preview))
}

#[derive(Debug, Deserialize)]
pub struct ConsoleQuery {
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct HoldRequest {
    pub command: String,
    #[serde(default)]
    pub arguments: Option<String>,
    #[serde(default)]
    pub rule_id: Option<String>,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
pub struct ResolveRequest {
    pub decision: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PreviewRequest {
    pub command: String,
    #[serde(default)]
    pub arguments: Option<String>,
}

fn rule_json(rule: &ModRule) -> serde_json::Value {
    json!({
        "id": rule.id,
        "name": rule.name,
        "origin": rule.origin,
        "position": rule.position,
        "command_pattern": rule.command_pattern,
        "argument_contains": rule.argument_contains,
        "action": rule.action,
        "reason": rule.reason,
        "enabled": rule.enabled,
        "created_at": rule.created_at,
    })
}

fn hold_json(hold: &ModHold) -> serde_json::Value {
    json!({
        "id": hold.id,
        "command": hold.command,
        "arguments": hold.arguments,
        "rule_id": hold.rule_id,
        "reason": hold.reason,
        "state": hold.state,
        "created_at": hold.created_at,
        "resolved_at": hold.resolved_at,
        "resolved_by": hold.resolved_by,
        "note": hold.note,
    })
}

fn audit_json(entry: &ModAuditEntry) -> serde_json::Value {
    json!({
        "id": entry.id,
        "command": entry.command,
        "decision": entry.decision,
        "rule_id": entry.rule_id,
        "reason": entry.reason,
        "actor": entry.actor,
        "created_at": entry.created_at,
    })
}

async fn read_chain(State(state): State<AppState>, Query(query): Query<ConsoleQuery>) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let mods = state.mods();
    let rules = match mods.list_rules(false).await {
        Ok(rules) => rules,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    let holds = match mods.list_holds(Some(HOLD_HELD), limit).await {
        Ok(holds) => holds,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    let audit = match mods.list_audit(limit).await {
        Ok(audit) => audit,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    Json(json!({
        "data": {
            "chain": rules.iter().map(rule_json).collect::<Vec<_>>(),
            "holds": holds.iter().map(hold_json).collect::<Vec<_>>(),
            "audit": audit.iter().map(audit_json).collect::<Vec<_>>(),
        }
    }))
    .into_response()
}

async fn read_audit(State(state): State<AppState>, Query(query): Query<ConsoleQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state.mods().list_audit(limit).await {
        Ok(audit) => Json(json!({
            "data": audit.iter().map(audit_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn read_holds(State(state): State<AppState>, Query(query): Query<ConsoleQuery>) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    match state.mods().list_holds(Some(HOLD_HELD), limit).await {
        Ok(holds) => Json(json!({
            "data": holds.iter().map(hold_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => phoenix_api_kernel::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            &error.public_message(),
        ),
    }
}

async fn create_hold(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
    Json(body): Json<HoldRequest>,
) -> Response {
    let actor = principal.id.to_string();
    let arguments = body.arguments.unwrap_or_default();
    let rule_id = body.rule_id.unwrap_or_else(|| "operator".to_string());
    let mods = state.mods();
    let hold = match mods
        .enqueue_hold(&body.command, &arguments, &rule_id, &body.reason)
        .await
    {
        Ok(hold) => hold,
        Err(error) => {
            return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    };
    let _ = mods
        .record_audit(
            &hold.command,
            ModDecision::Hold.as_str(),
            Some(&hold.rule_id),
            &hold.reason,
            &actor,
        )
        .await;
    (StatusCode::CREATED, Json(json!({"data": hold_json(&hold)}))).into_response()
}

async fn resolve_hold(
    State(state): State<AppState>,
    principal: phoenix_api_kernel::Principal,
    Path(id): Path<String>,
    Json(body): Json<ResolveRequest>,
) -> Response {
    let actor = principal.id.to_string();
    let decision = body.decision.trim();
    if decision != HOLD_APPROVED && decision != "released" {
        return phoenix_api_kernel::api_error(
            StatusCode::BAD_REQUEST,
            "a hold is either approved or released",
        );
    }
    let mods = state.mods();
    match mods
        .resolve_hold(&id, &actor, decision, body.note.as_deref())
        .await
    {
        Ok(Some(hold)) => {
            let _ = mods
                .record_audit(
                    &hold.command,
                    decision,
                    Some(&hold.rule_id),
                    hold.note.as_deref().unwrap_or("the hold was acted on"),
                    &actor,
                )
                .await;
            Json(json!({"data": hold_json(&hold)})).into_response()
        }
        Ok(None) => phoenix_api_kernel::api_error(
            StatusCode::NOT_FOUND,
            "no held command with that identifier",
        ),
        Err(error) => {
            phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &error.public_message())
        }
    }
}

async fn preview(State(state): State<AppState>, Json(body): Json<PreviewRequest>) -> Response {
    let rules = match state.mods().list_rules(true).await {
        Ok(rules) => rules,
        Err(error) => {
            return phoenix_api_kernel::api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                &error.public_message(),
            );
        }
    };
    let arguments = body.arguments.unwrap_or_default();
    let verdict = kernel::evaluate(&rules, &body.command, &arguments);
    Json(json!({
        "data": {
            "decision": verdict.decision.as_str(),
            "rule_id": verdict.rule_id,
            "reason": verdict.reason,
            "notes": verdict.notes,
            "trace": verdict.trace,
        }
    }))
    .into_response()
}
