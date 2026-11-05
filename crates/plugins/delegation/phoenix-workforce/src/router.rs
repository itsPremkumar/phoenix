//! Axum router for `phoenix.workforce.core` plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.workforce.core/v1/*`.

use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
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
