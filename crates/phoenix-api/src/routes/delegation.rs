//! The delegation v3 routing surface.
//!
//! Three shapes:
//!
//! - the routing picture: which backend is selected, whether it can run, and
//!   every registered backend with its availability and fix;
//! - the switch: select the global backend, optionally asking one session to
//!   rebuild its `delegate_task` at its next turn;
//! - the audit: the delegation route records of one run, oldest first.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use phoenix_agent::delegation;
use phoenix_identity::Principal;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

/// The delegation routing routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/delegation/routing", get(delegation_routing))
        .route("/api/delegation/backend", put(select_backend))
        .route(
            "/api/runs/{run_id}/delegations",
            get(list_run_delegations),
        )
        .route("/api/mcp/spend", get(mcp_spend))
}

/// The spend query: what one session has booked against one server's limit.
#[derive(Debug, Deserialize)]
pub struct McpSpendQuery {
    /// The MCP server id.
    pub server: String,
    /// The session key; defaults to the live session's key.
    #[serde(default)]
    pub session: Option<String>,
}

/// One server's spend picture: booked, limit, unit. `metered: false` when the
/// server declares no cost table — the gate is skipped for it entirely.
async fn mcp_spend(
    State(state): State<AppState>,
    Query(query): Query<McpSpendQuery>,
) -> Response {
    let session = query.session.unwrap_or_else(|| "default".to_string());
    match state.tools.mcp_spend(&query.server, &session) {
        Some((spent, limit, unit)) => Json(json!({
            "server": query.server,
            "session": session,
            "spent": spent,
            "limit": if limit > 0.0 { serde_json::Value::from(limit) } else { serde_json::Value::Null },
            "unit": unit,
            "metered": true,
        }))
        .into_response(),
        None => Json(json!({
            "server": query.server,
            "session": session,
            "spent": 0.0,
            "limit": serde_json::Value::Null,
            "unit": "credits",
            "metered": false,
        }))
        .into_response(),
    }
}

/// The routing picture: the selected backend, its status, and the registry.
async fn delegation_routing(State(state): State<AppState>) -> Response {
    let registry = delegation::global_registry();
    let switch = state.agent.delegation_switch();
    let configured = switch.current();
    let active = registry.backend_info(&configured);
    let backends = registry
        .list_names()
        .into_iter()
        .map(|name| registry.backend_info(&name).to_value())
        .collect::<Vec<_>>();
    Json(json!({
        "configured": configured,
        // Present only when the selected backend cannot run: the user-facing fix.
        "blocked_reason": if active.available { serde_json::Value::Null } else {
            serde_json::Value::String(active.reason.clone())
        },
        "backends": backends,
    }))
    .into_response()
}

/// The switch request.
#[derive(Debug, Deserialize)]
pub struct BackendSelect {
    /// The backend to select. Must name a registered, usable backend.
    pub backend: String,
    /// The session key whose `delegate_task` should be rebuilt at its next
    /// turn. Without it the new backend applies to sessions from their next
    /// start — a running session keeps the backend it was built from.
    #[serde(default)]
    pub rebuild_session: Option<String>,
}

/// Select the global delegation backend. A switch to a backend that cannot run
/// is refused before anything is written.
async fn select_backend(
    State(state): State<AppState>,
    Json(request): Json<BackendSelect>,
) -> Response {
    let switch = state.agent.delegation_switch();
    if let Err(reason) = switch.set_backend(&request.backend) {
        return crate::api_error(StatusCode::BAD_REQUEST, &reason);
    }
    if let Some(session) = request
        .rebuild_session
        .as_deref()
        .map(str::trim)
        .filter(|session| !session.is_empty())
    {
        switch.request_rebuild(session);
    }
    Json(json!({
        "configured": switch.current(),
        // The rebuilt session re-pins at its next tool assembly.
        "rebuild_requested": request.rebuild_session.is_some(),
    }))
    .into_response()
}

/// The delegation route records of one run, oldest first.
async fn list_run_delegations(
    State(state): State<AppState>,
    principal: Principal,
    Path(run_id): Path<String>,
) -> Response {
    let repository = state.delegation_repository.as_ref().map(|repository| {
        if principal.can_own_resources() {
            repository.scoped_to(&principal.id.to_string())
        } else {
            repository.clone()
        }
    });
    let records = match repository {
        Some(repository) => match repository.list_delegations(&run_id).await {
            Ok(records) => records,
            Err(error) => {
                return crate::api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &error.public_message(),
                );
            }
        },
        // No delegation store configured: the audit trail is simply absent,
        // which reads as an empty run.
        None => Vec::new(),
    };
    Json(json!({
        "data": records,
        "total": records.len(),
    }))
    .into_response()
}
