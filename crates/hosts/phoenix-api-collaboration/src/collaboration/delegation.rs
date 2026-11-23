use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Json, Router};
use phoenix_security::identity::Principal;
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

async fn select_backend(
    State(state): State<AppState>,
    Json(request): Json<BackendSelect>,
) -> Response {
    let switch = state.agent.delegation_switch();
    if let Err(reason) = switch.set_backend(&request.backend) {
        return phoenix_api_kernel::api_error(StatusCode::BAD_REQUEST, &reason);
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
        "rebuild_requested": request.rebuild_session.is_some(),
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
