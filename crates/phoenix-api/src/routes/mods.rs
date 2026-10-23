//! The mod kernel console.
//!
//! The console reads the ordered policy chain end to end: the chain itself, the commands
//! the chain contributed, the durable hold queue, the audit ledger and a preview of what
//! the chain would decide about a command.
//!
//! The preview does not apply anything. It reads the chain and reports the trace, so an
//! operator can see what a command would do before the command is run.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use phoenix_orchestrator::mods as kernel;
use phoenix_orchestrator::mods::ModDecision;
use phoenix_storage::mods::{ModAuditEntry, ModHold, ModRule, HOLD_APPROVED, HOLD_HELD};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The mod kernel routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/mods", get(read_chain))
        .route("/api/mods/audit", get(read_audit))
        .route("/api/mods/holds", get(read_holds).post(create_hold))
        .route("/api/mods/holds/{id}/resolve", post(resolve_hold))
        .route("/api/mods/preview", post(preview))
}

/// The query for the console.
#[derive(Debug, Deserialize)]
pub struct ConsoleQuery {
    /// The maximum number of entries to return.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The body of a hold.
#[derive(Debug, Deserialize)]
pub struct HoldRequest {
    /// The command that is being held.
    pub command: String,
    /// The arguments it was called with.
    #[serde(default)]
    pub arguments: Option<String>,
    /// The rule that holds it.
    #[serde(default)]
    pub rule_id: Option<String>,
    /// Why it is held.
    pub reason: String,
}

/// The body of a resolution.
#[derive(Debug, Deserialize)]
pub struct ResolveRequest {
    /// The decision: `approved` or `released`.
    pub decision: String,
    /// The note left when the hold was acted on.
    #[serde(default)]
    pub note: Option<String>,
}

/// The body of a preview.
#[derive(Debug, Deserialize)]
pub struct PreviewRequest {
    /// The command that would be run.
    pub command: String,
    /// The arguments it would be called with.
    #[serde(default)]
    pub arguments: Option<String>,
}

/// The JSON shape of one rule.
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

/// The JSON shape of one hold.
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

/// The JSON shape of one ledger entry.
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

/// The console: the chain, the hold queue and the ledger, read end to end.
async fn read_chain(State(state): State<AppState>, Query(query): Query<ConsoleQuery>) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let rules = match state.store.list_mod_rules(false).await {
        Ok(rules) => rules,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    let holds = match state.store.list_mod_holds(Some(HOLD_HELD), limit).await {
        Ok(holds) => holds,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
        }
    };
    let audit = match state.store.list_mod_audit(limit).await {
        Ok(audit) => audit,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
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

/// The audit ledger on its own.
async fn read_audit(State(state): State<AppState>, Query(query): Query<ConsoleQuery>) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    match state.store.list_mod_audit(limit).await {
        Ok(audit) => Json(json!({
            "data": audit.iter().map(audit_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// The hold queue.
async fn read_holds(State(state): State<AppState>, Query(query): Query<ConsoleQuery>) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    match state.store.list_mod_holds(Some(HOLD_HELD), limit).await {
        Ok(holds) => Json(json!({
            "data": holds.iter().map(hold_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Err(error) => crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message()),
    }
}

/// Put a command in the durable hold queue.
async fn create_hold(
    State(state): State<AppState>,
    principal: crate::Principal,
    Json(body): Json<HoldRequest>,
) -> Response {
    let actor = principal.id.to_string();
    let arguments = body.arguments.unwrap_or_default();
    let rule_id = body.rule_id.unwrap_or_else(|| "operator".to_string());
    let hold = match state
        .store
        .enqueue_mod_hold(&body.command, &arguments, &rule_id, &body.reason)
        .await
    {
        Ok(hold) => hold,
        Err(error) => return crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    };
    let _ = state
        .store
        .record_mod_audit(
            &hold.command,
            ModDecision::Hold.as_str(),
            Some(&hold.rule_id),
            &hold.reason,
            &actor,
        )
        .await;
    (StatusCode::CREATED, Json(json!({"data": hold_json(&hold)}))).into_response()
}

/// Act on a hold.
///
/// The act is admin-gated by the ledger rather than by a role: the decision records who
/// made it, and a hold nobody acts on stays in the queue.
async fn resolve_hold(
    State(state): State<AppState>,
    principal: crate::Principal,
    Path(id): Path<String>,
    Json(body): Json<ResolveRequest>,
) -> Response {
    let actor = principal.id.to_string();
    let decision = body.decision.trim();
    if decision != HOLD_APPROVED && decision != "released" {
        return crate::api_error(
            StatusCode::BAD_REQUEST,
            "a hold is either approved or released",
        );
    }
    match state
        .store
        .resolve_mod_hold(&id, &actor, decision, body.note.as_deref())
        .await
    {
        Ok(Some(hold)) => {
            let _ = state
                .store
                .record_mod_audit(
                    &hold.command,
                    decision,
                    Some(&hold.rule_id),
                    hold.note.as_deref().unwrap_or("the hold was acted on"),
                    &actor,
                )
                .await;
            Json(json!({"data": hold_json(&hold)})).into_response()
        }
        Ok(None) => crate::api_error(
            StatusCode::NOT_FOUND,
            "no held command with that identifier",
        ),
        Err(error) => crate::api_error(StatusCode::BAD_REQUEST, &error.public_message()),
    }
}

/// Preview what the chain would decide about a command.
///
/// The preview applies nothing: it reads the chain and reports the trace.
async fn preview(State(state): State<AppState>, Json(body): Json<PreviewRequest>) -> Response {
    let rules = match state.store.list_mod_rules(true).await {
        Ok(rules) => rules,
        Err(error) => {
            return crate::api_error(StatusCode::INTERNAL_SERVER_ERROR, &error.public_message());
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
