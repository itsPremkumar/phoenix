//! Axum HTTP Router for `phoenix.persistence.core` Plugin.
//!
//! Exposes namespaced endpoints under `/api/plugins/phoenix.persistence.core/v1/*`.

use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::persistence::backup::BackupEngine;
use crate::persistence::checkpoint::{CheckpointStore, WorkflowCheckpoint};
use crate::persistence::idempotency::IdempotencyLedger;
use crate::persistence::journal::ExecutionJournal;
use crate::persistence::recovery::RecoveryCoordinator;
use crate::persistence::supervisor::ServiceSupervisor;

#[derive(Clone)]
pub struct PersistenceApiState {
    pub checkpoints: Arc<CheckpointStore>,
    pub journal: Arc<ExecutionJournal>,
    pub idempotency: Arc<IdempotencyLedger>,
    pub recovery: Arc<RecoveryCoordinator>,
    pub supervisor: Arc<ServiceSupervisor>,
}

#[derive(Deserialize)]
pub struct RecoveryEvalRequest {
    pub task_id: String,
    pub run_id: String,
    pub has_external_side_effect: bool,
    pub idempotency_key: Option<String>,
}

#[derive(Deserialize)]
pub struct BackupRequest {
    pub tables: Vec<String>,
    pub artifacts_count: usize,
    pub total_bytes: u64,
    pub checksum: String,
}

pub fn create_router(
    checkpoints: Arc<CheckpointStore>,
    journal: Arc<ExecutionJournal>,
    idempotency: Arc<IdempotencyLedger>,
    supervisor: Arc<ServiceSupervisor>,
) -> Router {
    let recovery = Arc::new(RecoveryCoordinator::new(
        (*checkpoints).clone(),
        (*idempotency).clone(),
    ));

    let state = PersistenceApiState {
        checkpoints,
        journal,
        idempotency,
        recovery,
        supervisor,
    };

    Router::new()
        .route("/checkpoints/{run_id}", get(get_checkpoint))
        .route("/checkpoints", post(save_checkpoint))
        .route("/journal/{run_id}", get(get_journal))
        .route("/recovery/evaluate", post(evaluate_recovery))
        .route("/backup/manifest", post(create_backup_manifest))
        .with_state(state)
}

async fn get_checkpoint(
    State(state): State<PersistenceApiState>,
    Path(run_id): Path<String>,
) -> Response {
    match state.checkpoints.get_latest_checkpoint(&run_id).await {
        Some(cp) => Json(json!(cp)).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "No checkpoint found for run" })),
        )
            .into_response(),
    }
}

async fn save_checkpoint(
    State(state): State<PersistenceApiState>,
    Json(cp): Json<WorkflowCheckpoint>,
) -> Response {
    state.checkpoints.save_checkpoint(cp).await;
    Json(json!({ "status": "saved" })).into_response()
}

async fn get_journal(
    State(state): State<PersistenceApiState>,
    Path(run_id): Path<String>,
) -> Response {
    let entries = state.journal.read_run(&run_id).await;
    Json(json!(entries)).into_response()
}

async fn evaluate_recovery(
    State(state): State<PersistenceApiState>,
    Json(req): Json<RecoveryEvalRequest>,
) -> Response {
    let report = state
        .recovery
        .evaluate_recovery(
            &req.task_id,
            &req.run_id,
            req.has_external_side_effect,
            req.idempotency_key.as_deref(),
        )
        .await;

    Json(json!(report)).into_response()
}

async fn create_backup_manifest(
    Json(req): Json<BackupRequest>,
) -> Response {
    let manifest = BackupEngine::create_manifest(
        req.tables,
        req.artifacts_count,
        req.total_bytes,
        &req.checksum,
    );
    Json(json!(manifest)).into_response()
}
