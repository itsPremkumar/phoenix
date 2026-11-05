//! Axum router for `phoenix.workforce.core` plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.workforce.core/v1/*`.

use axum::{
    extract::{Extension, Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use phoenix_security::identity::{Action, Permission, Principal, RbacPolicy, Resource};
use phoenix_storage_surrealdb::{RoutingDecisionRow, RoutingRepository};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::roster::{WorkerSpec, WorkforceRoster};

#[derive(Clone)]
pub struct WorkforceApiState {
    pub roster: Arc<WorkforceRoster>,
}

#[derive(Deserialize)]
pub struct RegisterWorkerRequest {
    pub worker_id: String,
    pub name: String,
    pub role: String,
    pub capabilities: Vec<String>,
    pub max_concurrent_tasks: Option<u32>,
}

pub fn create_router(roster: Arc<WorkforceRoster>) -> Router {
    let state = WorkforceApiState { roster };

    Router::new()
        .route("/health", get(health_check))
        .route("/roster", get(list_roster).post(register_worker))
        .route("/roster/{id}", get(get_worker))
        .with_state(state)
}

#[derive(Clone)]
struct RoutingApiState {
    repository: Arc<dyn RoutingRepository>,
    policy: Arc<RbacPolicy>,
}

#[derive(Deserialize)]
struct RoutingDecisionQuery {
    limit: Option<usize>,
}

/// Add the durable routing-decision surface to the workforce plugin router.
pub fn create_router_with_routing(
    roster: Arc<WorkforceRoster>,
    repository: Arc<dyn RoutingRepository>,
    policy: Arc<RbacPolicy>,
) -> Router {
    let routing_state = RoutingApiState { repository, policy };
    create_router(roster).merge(
        Router::new()
            .route("/routing/decisions", get(list_routing_decisions))
            .with_state(routing_state),
    )
}

/// Serialize routing-decision rows for both the plugin route and the compatibility API.
pub fn routing_decisions_json(decisions: Vec<RoutingDecisionRow>) -> Value {
    json!({
        "data": decisions.into_iter().map(|decision| json!({
            "id": decision.id,
            "run_id": decision.run_id,
            "parent_run_id": decision.parent_run_id,
            "task_digest": decision.task_digest,
            "required_capabilities": decision.required_capabilities,
            "candidates": decision.candidates,
            "selected_bot_id": decision.selected_bot_id,
            "selected_bot_name": decision.selected_bot_name,
            "method": decision.method,
            "reason": decision.reason,
            "created_at": decision.created_at,
        })).collect::<Vec<_>>(),
    })
}

async fn list_routing_decisions(
    State(state): State<RoutingApiState>,
    Extension(principal): Extension<Principal>,
    Query(query): Query<RoutingDecisionQuery>,
) -> Result<Json<Value>, StatusCode> {
    if !state
        .policy
        .allows(&principal, Permission::new(Resource::Bots, Action::Read))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let repository = if principal.can_own_resources() {
        state.repository.scoped_to(&principal.id.to_string())
    } else {
        state.repository
    };
    let decisions = repository
        .list_routing_decisions(limit)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(routing_decisions_json(decisions)))
}

async fn health_check() -> Response {
    Json(json!({
        "status": "healthy",
        "plugin": "phoenix.workforce.core",
        "version": "0.1.0"
    }))
    .into_response()
}

async fn list_roster(State(state): State<WorkforceApiState>) -> Response {
    let workers = state.roster.list();
    Json(json!(workers)).into_response()
}

async fn get_worker(Path(id): Path<String>, State(state): State<WorkforceApiState>) -> Response {
    match state.roster.get(&id) {
        Some(worker) => Json(json!(worker)).into_response(),
        None => (
            axum::http::StatusCode::NOT_FOUND,
            Json(json!({"error": "Worker not found"})),
        )
            .into_response(),
    }
}

async fn register_worker(
    State(state): State<WorkforceApiState>,
    Json(req): Json<RegisterWorkerRequest>,
) -> Response {
    let spec = WorkerSpec {
        worker_id: req.worker_id,
        name: req.name,
        role: req.role,
        capabilities: req.capabilities,
        max_concurrent_tasks: req.max_concurrent_tasks.unwrap_or(4),
        assigned_tasks: 0,
        active: true,
        updated_at: Utc::now(),
    };
    let registered = state.roster.register(spec);
    Json(json!(registered)).into_response()
}

#[cfg(test)]
mod tests {
    #[test]
    fn routing_decisions_keep_the_legacy_data_envelope() {
        let report = super::routing_decisions_json(Vec::new());
        assert_eq!(report["data"], serde_json::json!([]));
    }
}
