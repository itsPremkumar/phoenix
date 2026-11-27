use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use phoenix_surreal_engine::{value, SurrealEngine, LOCAL_OWNER_SCOPE};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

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

#[derive(Clone, SurrealValue)]
struct CheckpointRow {
    id: RecordId,
    record_id: String,
    owner_id: String,
    run_id: String,
    payload: String,
    created_at: Datetime,
}

/// In-memory checkpoints are a projection of `persistence_checkpoint` in
/// SurrealDB. When no engine is supplied the store stays in-memory (the
/// historical behaviour); `load()` hydrates the projection at startup.
#[derive(Clone)]
pub struct CheckpointStore {
    engine: Option<SurrealEngine>,
    owner_id: String,
    checkpoints: Arc<RwLock<HashMap<String, WorkflowCheckpoint>>>,
}

impl Default for CheckpointStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CheckpointStore {
    pub fn new() -> Self {
        Self::with_owner(None, LOCAL_OWNER_SCOPE)
    }

    pub fn with_engine(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self::with_owner(Some(engine), owner_id)
    }

    fn with_owner(engine: Option<SurrealEngine>, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
            checkpoints: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    fn row_id(&self, run_id: &str) -> String {
        format!("{}::{}", self.owner_id, run_id)
    }

    /// Load every checkpoint owned by this store into the projection.
    pub async fn load(&self) -> std::result::Result<usize, String> {
        let Some(engine) = &self.engine else {
            return Ok(0);
        };
        let rows: Vec<CheckpointRow> = engine
            .query_with(
                "SELECT * FROM persistence_checkpoint WHERE owner_id = $owner;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(|error| format!("cannot load checkpoints: {error}"))?;
        let mut loaded = 0;
        let mut map = self.checkpoints.write().await;
        for row in rows {
            let checkpoint: WorkflowCheckpoint = serde_json::from_str(&row.payload)
                .map_err(|error| format!("cannot decode checkpoint {}: {error}", row.record_id))?;
            map.insert(checkpoint.run_id.clone(), checkpoint);
            loaded += 1;
        }
        Ok(loaded)
    }

    /// Persist first; only then update the projection. An error is returned
    /// so callers that must not lose work can surface it.
    pub async fn try_save_checkpoint(
        &self,
        checkpoint: WorkflowCheckpoint,
    ) -> std::result::Result<(), String> {
        if let Some(engine) = &self.engine {
            let key = self.row_id(&checkpoint.run_id);
            let payload = serde_json::to_string(&checkpoint)
                .map_err(|error| format!("cannot encode checkpoint: {error}"))?;
            let created_at: Datetime = checkpoint
                .created_at
                .to_rfc3339()
                .parse()
                .map_err(|error| format!("invalid checkpoint timestamp: {error}"))?;
            let row = CheckpointRow {
                id: RecordId::new("persistence_checkpoint", key.as_str()),
                record_id: key,
                owner_id: self.owner_id.clone(),
                run_id: checkpoint.run_id.clone(),
                payload,
                created_at,
            };
            let _: Option<CheckpointRow> = engine
                .db()
                .upsert(row.id.clone())
                .content(row)
                .await
                .map_err(|error| format!("cannot persist checkpoint: {error}"))?;
        }
        let mut map = self.checkpoints.write().await;
        map.insert(checkpoint.run_id.clone(), checkpoint);
        Ok(())
    }

    pub async fn save_checkpoint(&self, checkpoint: WorkflowCheckpoint) {
        if let Err(error) = self.try_save_checkpoint(checkpoint).await {
            tracing::warn!(%error, "checkpoint could not be persisted");
        }
    }

    pub async fn get_latest_checkpoint(&self, run_id: &str) -> Option<WorkflowCheckpoint> {
        let map = self.checkpoints.read().await;
        map.get(run_id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkpoint(run_id: &str) -> WorkflowCheckpoint {
        WorkflowCheckpoint {
            checkpoint_id: "cp-1".into(),
            run_id: run_id.into(),
            completed_step_ids: vec!["a".into()],
            pending_step_ids: vec!["b".into()],
            step_outputs: HashMap::new(),
            context_snapshot_ref: None,
            consumed_budget_usd: 0.5,
            created_at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn in_memory_store_keeps_the_historical_projection() {
        let store = CheckpointStore::new();
        store.save_checkpoint(checkpoint("run-1")).await;
        assert_eq!(
            store
                .get_latest_checkpoint("run-1")
                .await
                .expect("checkpoint present")
                .checkpoint_id,
            "cp-1"
        );
        assert_eq!(store.load().await.expect("no engine is a no-op"), 0);
    }

    #[tokio::test]
    async fn durable_store_survives_a_new_projection() {
        let engine = SurrealEngine::open_in_memory()
            .await
            .expect("engine opens with the durability migration");
        let write = CheckpointStore::with_engine(engine.clone(), "owner-a");
        write
            .try_save_checkpoint(checkpoint("run-durable"))
            .await
            .expect("checkpoint persists");
        let read = CheckpointStore::with_engine(engine, "owner-a");
        assert_eq!(read.load().await.expect("load succeeds"), 1);
        assert!(read.get_latest_checkpoint("run-durable").await.is_some());

        let other = CheckpointStore::with_engine(
            SurrealEngine::open_in_memory().await.expect("second engine"),
            "owner-a",
        );
        assert_eq!(other.load().await.expect("empty store loads"), 0);
    }
}
