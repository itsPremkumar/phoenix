use axum::http::StatusCode;
use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::persistence::backup::BackupEngine;
use crate::persistence::checkpoint::{CheckpointStore, WorkflowCheckpoint};
use crate::persistence::idempotency::IdempotencyLedger;
use crate::persistence::journal::ExecutionJournal;
use crate::persistence::recovery::RecoveryCoordinator;
use crate::persistence::supervisor::ServiceSupervisor;

#[derive(Clone, Debug)]
pub struct PersistenceApiState {
    pub checkpoints: Arc<CheckpointStore>,
    pub journal: Arc<ExecutionJournal>,
    pub idempotency: Arc<IdempotencyLedger>,
    pub recovery: Arc<RecoveryCoordinator>,
    pub supervisor: Arc<ServiceSupervisor>,
}

#[derive(Debug, Deserialize)]
pub struct RecoveryEvalRequest {
    pub task_id: String,
    pub run_id: String,
    pub has_external_side_effect: bool,
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Deserialize)]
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
    save_checkpoint_response(state.checkpoints.try_save_checkpoint(cp).await)
}

/// Map a checkpoint save outcome to an HTTP response. The error is logged for
/// operators but never echoed to the client, which could leak storage details.
fn save_checkpoint_response(result: Result<(), String>) -> Response {
    match result {
        Ok(()) => Json(json!({ "status": "saved" })).into_response(),
        Err(error) => {
            tracing::warn!(%error, "checkpoint could not be persisted");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "checkpoint could not be persisted" })),
            )
                .into_response()
        }
    }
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

async fn create_backup_manifest(Json(req): Json<BackupRequest>) -> Response {
    let manifest = BackupEngine::create_manifest(
        req.tables,
        req.artifacts_count,
        req.total_bytes,
        &req.checksum,
    );
    Json(json!(manifest)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;
    use chrono::Utc;
    use std::collections::HashMap;

    fn sample_checkpoint() -> WorkflowCheckpoint {
        WorkflowCheckpoint {
            checkpoint_id: "cp-1".into(),
            run_id: "run-1".into(),
            completed_step_ids: vec!["a".into()],
            pending_step_ids: vec!["b".into()],
            step_outputs: HashMap::new(),
            context_snapshot_ref: None,
            consumed_budget_usd: 0.5,
            created_at: Utc::now(),
        }
    }

    fn test_state() -> PersistenceApiState {
        PersistenceApiState {
            checkpoints: Arc::new(CheckpointStore::new()),
            journal: Arc::new(ExecutionJournal::new()),
            idempotency: Arc::new(IdempotencyLedger::new()),
            recovery: Arc::new(RecoveryCoordinator::new(
                CheckpointStore::new(),
                IdempotencyLedger::new(),
            )),
            supervisor: Arc::new(ServiceSupervisor::default()),
        }
    }

    #[tokio::test]
    async fn save_checkpoint_handler_reports_success() {
        let response = save_checkpoint(State(test_state()), Json(sample_checkpoint())).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body is readable");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("response is JSON");
        assert_eq!(
            value.get("status").and_then(|status| status.as_str()),
            Some("saved")
        );
    }

    #[tokio::test]
    async fn failed_checkpoint_save_maps_to_redacted_500() {
        let response = save_checkpoint_response(Err("secret owner::run detail".into()));
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body is readable");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("response is JSON");
        assert_eq!(
            value.get("error").and_then(|error| error.as_str()),
            Some("checkpoint could not be persisted")
        );
        let text = String::from_utf8_lossy(&body);
        assert!(
            !text.contains("secret owner::run detail"),
            "the raw storage error must not reach the client"
        );
    }
}
