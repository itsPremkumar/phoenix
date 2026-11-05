//! Automation Plugin API Routes.
//!
//! Provides namespaced HTTP endpoints for Phoenix Automation scheduler:
//! `/api/plugins/phoenix.automation.core/v1/*`

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::automations::service::{AutomationService, CreateAutomation};

#[derive(Clone)]
pub struct AutomationApiState {
    pub service: Arc<AutomationService>,
}

#[derive(Debug, Deserialize)]
pub struct ListJobsQuery {
    pub owner_id: Option<String>,
    pub include_disabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct ToggleJobRequest {
    pub enabled: bool,
}

pub fn create_router(service: Arc<AutomationService>) -> Router {
    let state = Arc::new(AutomationApiState { service });

    Router::new()
        .route("/health", get(health_check))
        .route("/jobs", get(list_jobs).post(create_job))
        .route("/jobs/{id}", get(get_job).delete(delete_job))
        .route("/jobs/{id}/run", post(run_job_now))
        .route("/jobs/{id}/toggle", post(toggle_job))
        .route("/runs", get(list_recent_runs))
        .with_state(state)
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.automation.core",
        "tier": "scheduler"
    }))
}

async fn list_jobs(
    State(state): State<Arc<AutomationApiState>>,
    Query(query): Query<ListJobsQuery>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let include_disabled = query.include_disabled.unwrap_or(true);
    match state
        .service
        .list(query.owner_id.as_deref(), include_disabled)
        .await
    {
        Ok(jobs) => Ok(Json(json!({ "jobs": jobs, "count": jobs.len() }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn create_job(
    State(state): State<Arc<AutomationApiState>>,
    Json(payload): Json<CreateAutomation>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.service.create(payload).await {
        Ok(job) => Ok(Json(json!({ "status": "created", "job": job }))),
        Err(err) => Err((StatusCode::BAD_REQUEST, err.to_string())),
    }
}

async fn get_job(
    State(state): State<Arc<AutomationApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.service.get(&id).await {
        Ok(Some(job)) => Ok(Json(json!({ "job": job }))),
        Ok(None) => Err((StatusCode::NOT_FOUND, format!("Job {id} not found"))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn delete_job(
    State(state): State<Arc<AutomationApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.service.remove(&id).await {
        Ok(removed) => Ok(Json(json!({ "status": "deleted", "removed": removed }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn run_job_now(
    State(state): State<Arc<AutomationApiState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.service.run_now(&id).await {
        Ok(Some(run)) => Ok(Json(json!({ "status": "dispatched", "run": run }))),
        Ok(None) => Err((
            StatusCode::NOT_FOUND,
            format!("Job {id} not found or not runnable"),
        )),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn toggle_job(
    State(state): State<Arc<AutomationApiState>>,
    Path(id): Path<String>,
    Json(payload): Json<ToggleJobRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.service.set_enabled(&id, payload.enabled).await {
        Ok(job) => Ok(Json(json!({ "status": "updated", "job": job }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}

async fn list_recent_runs(
    State(state): State<Arc<AutomationApiState>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    match state.service.recent_runs(50).await {
        Ok(runs) => Ok(Json(json!({ "runs": runs, "count": runs.len() }))),
        Err(err) => Err((StatusCode::INTERNAL_SERVER_ERROR, err.to_string())),
    }
}
