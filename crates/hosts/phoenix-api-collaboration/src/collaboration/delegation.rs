use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use phoenix_security::identity::{Action, Principal, Resource};
use serde::Deserialize;
use serde_json::json;

use phoenix_api_kernel::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/delegation/routing", get(delegation_routing))
        .route("/api/delegation/backend", put(select_backend))
        .route("/api/runs/{run_id}/delegations", get(list_run_delegations))
        .route("/api/mcp/spend", get(mcp_spend))
}

#[derive(Debug, Deserialize)]
pub struct McpSpendQuery {
    pub server: String,
    #[serde(default)]
    pub session: Option<String>,
}

async fn mcp_spend(State(state): State<AppState>, Query(query): Query<McpSpendQuery>) -> Response {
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

async fn delegation_routing(State(state): State<AppState>) -> Response {
    let registry = state.agent.delegation_registry();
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
        "blocked_reason": if active.available { serde_json::Value::Null } else {
            serde_json::Value::String(active.reason.clone())
        },
        "backends": backends,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct BackendSelect {
    pub backend: String,
    #[serde(default)]
    pub rebuild_session: Option<String>,
}

/// The session a rebuild was actually requested for: trimmed, and absent when
/// the client sent a blank value. The old handler answered `rebuild_requested:
/// true` for `"   "` while recording nothing.
fn requested_rebuild_session(request: &BackendSelect) -> Option<&str> {
    request
        .rebuild_session
        .as_deref()
        .map(str::trim)
        .filter(|session| !session.is_empty())
}

async fn select_backend(
    State(state): State<AppState>,
    principal: Principal,
    Json(request): Json<BackendSelect>,
) -> Response {
    // The delegation switch is one process-wide default, so changing it is a
    // global settings write, not a per-subagent action.
    if let Err(response) = phoenix_api_kernel::require_permission(
        &state,
        &principal,
        Resource::Settings,
        Action::Write,
    ) {
        return response;
    }
    let switch = state.agent.delegation_switch();
    if let Err(reason) = switch.set_backend(&request.backend) {
        return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &reason);
    }
    let rebuild_session = requested_rebuild_session(&request);
    let rebuild_requested =
        rebuild_session.is_some_and(|session| switch.request_rebuild(session));
    Json(json!({
        "configured": switch.current(),
        // Sessions that already ran keep the backend they pinned; the new
        // default reaches sessions without a pin, plus the named session when
        // one was rebuilt. The answer says which of those actually happened.
        "scope": if rebuild_requested {
            "process_default_and_named_session"
        } else {
            "process_default"
        },
        "rebuild_requested": rebuild_requested,
        "rebuild_session": rebuild_session,
    }))
    .into_response()
}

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
                return phoenix_api_kernel::api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    &error.public_message(),
                );
            }
        },
        None => Vec::new(),
    };
    Json(json!({
        "data": records,
        "total": records.len(),
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(rebuild: Option<&str>) -> BackendSelect {
        BackendSelect {
            backend: "auto".to_owned(),
            rebuild_session: rebuild.map(str::to_owned),
        }
    }

    #[test]
    fn a_blank_rebuild_session_is_not_reported_as_requested() {
        assert_eq!(requested_rebuild_session(&request(None)), None);
        assert_eq!(requested_rebuild_session(&request(Some(""))), None);
        assert_eq!(requested_rebuild_session(&request(Some("   "))), None);
        assert_eq!(
            requested_rebuild_session(&request(Some(" thread-1 "))),
            Some("thread-1")
        );
    }
}
