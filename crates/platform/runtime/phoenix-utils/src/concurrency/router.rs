use axum::http::StatusCode;
use axum::{
    extract::State,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::concurrency::intake::{QueuedTask, TaskIntakeQueue};
use crate::concurrency::leases::LeaseManager;
use crate::concurrency::pools::WorkerPoolManager;
use crate::concurrency::resources::DynamicBackpressureController;
use crate::concurrency::scheduler::DagScheduler;

#[derive(Clone)]
pub struct ConcurrencyApiState {
    pub intake: TaskIntakeQueue,
    pub scheduler: Arc<DagScheduler>,
    pub pools: WorkerPoolManager,
    pub backpressure: Arc<DynamicBackpressureController>,
    pub leases: Arc<LeaseManager>,
}

impl std::fmt::Debug for ConcurrencyApiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConcurrencyApiState")
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Deserialize)]
pub struct HeartbeatRequest {
    pub task_id: String,
    pub worker_id: String,
}

pub fn create_router(
    intake: TaskIntakeQueue,
    scheduler: Arc<DagScheduler>,
    pools: WorkerPoolManager,
    backpressure: Arc<DynamicBackpressureController>,
    leases: Arc<LeaseManager>,
) -> Router {
    let state = ConcurrencyApiState {
        intake,
        scheduler,
        pools,
        backpressure,
        leases,
    };

    Router::new()
        .route("/tasks/submit", post(submit_task))
        .route("/tasks/next", get(get_next_task))
        .route("/pools/stats", get(get_pool_stats))
        .route("/vitals", get(get_vitals))
        .route("/leases/heartbeat", post(heartbeat_lease))
        .with_state(state)
}

async fn submit_task(
    State(state): State<ConcurrencyApiState>,
    Json(task): Json<QueuedTask>,
) -> Response {
    state.intake.submit(task).await;
    Json(json!({ "status": "queued" })).into_response()
}

async fn get_next_task(State(state): State<ConcurrencyApiState>) -> Response {
    match state.intake.pop_next().await {
        Some(task) => Json(json!(task)).into_response(),
        None => (
            StatusCode::NO_CONTENT,
            Json(json!({ "status": "queue_empty" })),
        )
            .into_response(),
    }
}

async fn get_pool_stats(State(state): State<ConcurrencyApiState>) -> Response {
    let pool_stats = state.pools.stats();
    Json(json!(pool_stats)).into_response()
}

async fn get_vitals(State(state): State<ConcurrencyApiState>) -> Response {
    let vitals = state.backpressure.get_vitals().await;
    Json(json!(vitals)).into_response()
}

async fn heartbeat_lease(
    State(state): State<ConcurrencyApiState>,
    Json(req): Json<HeartbeatRequest>,
) -> Response {
    match state.leases.heartbeat(&req.task_id, &req.worker_id).await {
        Ok(expires_at) => Json(json!({ "expires_at": expires_at })).into_response(),
        Err(err) => (StatusCode::CONFLICT, Json(json!({ "error": err }))).into_response(),
    }
}
