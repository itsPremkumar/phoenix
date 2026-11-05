//! Boot-Time Crash Recovery Coordinator.
//!
//! Scans storage upon startup for stale worker leases, verifies idempotency
//! records for in-flight tasks, and re-enqueues interrupted jobs without data loss.

use crate::persistence::checkpoint::CheckpointStore;
use crate::persistence::idempotency::IdempotencyLedger;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaleTaskReport {
    pub task_id: String,
    pub run_id: String,
    pub last_checkpoint_id: Option<String>,
    pub was_recovered: bool,
    pub requires_human_review: bool,
    pub reason: String,
}

pub struct RecoveryCoordinator {
    checkpoints: CheckpointStore,
    idempotency: IdempotencyLedger,
}

impl RecoveryCoordinator {
    pub fn new(checkpoints: CheckpointStore, idempotency: IdempotencyLedger) -> Self {
        Self {
            checkpoints,
            idempotency,
        }
    }

    /// Performs recovery evaluation on an interrupted task found in storage.
    pub async fn evaluate_recovery(
        &self,
        task_id: &str,
        run_id: &str,
        has_external_side_effect: bool,
        idempotency_key: Option<&str>,
    ) -> StaleTaskReport {
        let checkpoint = self.checkpoints.get_latest_checkpoint(run_id).await;

        if !has_external_side_effect {
            // Pure computation or read-only: safely re-run from checkpoint
            return StaleTaskReport {
                task_id: task_id.to_string(),
                run_id: run_id.to_string(),
                last_checkpoint_id: checkpoint.map(|c| c.checkpoint_id),
                was_recovered: true,
                requires_human_review: false,
                reason: "Read-only or internal computation safely re-queued from checkpoint".into(),
            };
        }

        // Side-effect task: must inspect idempotency ledger
        let Some(key) = idempotency_key else {
            return StaleTaskReport {
                task_id: task_id.to_string(),
                run_id: run_id.to_string(),
                last_checkpoint_id: checkpoint.map(|c| c.checkpoint_id),
                was_recovered: false,
                requires_human_review: true,
                reason: "Task had side effects but lacked an idempotency key; requires human verification".into(),
            };
        };

        match self.idempotency.check(key).await {
            Some(rec) if rec.is_committed => StaleTaskReport {
                task_id: task_id.to_string(),
                run_id: run_id.to_string(),
                last_checkpoint_id: checkpoint.map(|c| c.checkpoint_id),
                was_recovered: true,
                requires_human_review: false,
                reason:
                    "External side effect already succeeded prior to crash; advanced to next step"
                        .into(),
            },
            Some(_) => StaleTaskReport {
                task_id: task_id.to_string(),
                run_id: run_id.to_string(),
                last_checkpoint_id: checkpoint.map(|c| c.checkpoint_id),
                was_recovered: false,
                requires_human_review: true,
                reason:
                    "Side effect was in-flight at crash; uncertain remote status requires review"
                        .into(),
            },
            None => StaleTaskReport {
                task_id: task_id.to_string(),
                run_id: run_id.to_string(),
                last_checkpoint_id: checkpoint.map(|c| c.checkpoint_id),
                was_recovered: true,
                requires_human_review: false,
                reason: "Side effect was not started before crash; safe to retry".into(),
            },
        }
    }
}
