//! Deterministic Workflow Checkpoints.
//!
//! Stores execution state at strict node boundaries so tasks can resume
//! seamlessly after crashes without duplicate execution of completed steps.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowCheckpoint {
    pub checkpoint_id: String,
    pub run_id: String,
    pub completed_step_ids: Vec<String>,
    pub pending_step_ids: Vec<String>,
    pub step_outputs: HashMap<String, Value>,
    pub context_snapshot_ref: Option<String>,
    pub consumed_budget_usd: f64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct CheckpointStore {
    checkpoints: Arc<RwLock<HashMap<String, WorkflowCheckpoint>>>,
}

impl Default for CheckpointStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CheckpointStore {
    pub fn new() -> Self {
        Self {
            checkpoints: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Saves a deterministic checkpoint for an ongoing run.
    pub async fn save_checkpoint(&self, checkpoint: WorkflowCheckpoint) {
        let mut map = self.checkpoints.write().await;
        map.insert(checkpoint.run_id.clone(), checkpoint);
    }

    /// Fetches the latest checkpoint for resuming an interrupted run.
    pub async fn get_latest_checkpoint(&self, run_id: &str) -> Option<WorkflowCheckpoint> {
        let map = self.checkpoints.read().await;
        map.get(run_id).cloned()
    }
}
