//! Shared route helpers extracted from phoenix-api so route crates can depend
//! on them without a cycle.

#![allow(unused_imports, unused_mut, unused_variables, dead_code)]

pub use phoenix_api_kernel::*;

pub mod parity_helpers;

/// Additive convenience re-export; the full set stays available under
/// `parity_helpers::*` (and kernel items via the glob above).
pub use parity_helpers::{ErrorField, ResponseProfile};

/// Shared read-only permission check used by enterprise/parity route modules.
pub fn require_workflows_read(
    state: &AppState,
    principal: &Principal,
) -> Result<(), axum::response::Response> {
    require_permission(
        state,
        principal,
        phoenix_security::identity::Resource::Workflows,
        phoenix_security::identity::Action::Read,
    )
}

use axum::http::StatusCode;
use axum::response::Response;
use phoenix_core::{ApprovalId, GoalId, TaskId};
use phoenix_storage_surrealdb::ApprovalRow;
use serde_json::{json, Value};
use std::str::FromStr;

pub fn approval_json(row: ApprovalRow) -> Value {
    json!({"id":row.id,"run_id":row.run_id,"thread_id":row.thread_id,"tool":row.tool,
        "call_id":row.call_id,"argument_digest":row.argument_digest,"risk":row.risk,
        "reason":row.reason,"state":row.state,"decision_scope":row.decision_scope,
        "created_at":row.created_at,
        "expires_at":row.expires_at,"decided_at":row.decided_at,"actor":row.actor})
}

pub fn parse_goal_task_ids(raw_goal_id: &str, raw_task_id: &str) -> Result<(GoalId, TaskId), Response> {
    let goal_id = GoalId::from_str(raw_goal_id)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid goal id"))?;
    let task_id = TaskId::from_str(raw_task_id)
        .map_err(|_| api_error(StatusCode::BAD_REQUEST, "invalid task id"))?;
    Ok((goal_id, task_id))
}

pub async fn resolve_owner(state: &AppState, principal: &Principal) -> Option<String> {
    if principal.can_own_resources() {
        return Some(principal.id.to_string());
    }
    match state.auth.identity().list_users().await {
        Ok(users) if users.len() == 1 => Some(users[0].id.to_string()),
        Ok(users) if users.is_empty() && !state.auth.is_enabled() => {
            Some(memory_owner_for_principal(principal))
        }
        _ => None,
    }
}

