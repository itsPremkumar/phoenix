//! SurrealDB routing decision repository.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::{RoutingDecision, RoutingDecisionRow, RoutingMethod, RoutingRepository};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::{SurrealCoreStore, SurrealResult};

#[derive(Debug, Clone, Serialize, Deserialize, SurrealValue)]
struct RoutingDecisionRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    run_id: Option<RecordId>,
    parent_run_id: Option<RecordId>,
    task_digest: String,
    required_capabilities: String,
    candidates_json: String,
    selected_bot_id: Option<String>,
    selected_bot_name: Option<String>,
    method: String,
    reason: Option<String>,
    created_at: Datetime,
}

fn storage(error: impl std::fmt::Display) -> PhoenixError {
    PhoenixError::Storage(error.to_string())
}

fn row_to_decision(record: RoutingDecisionRecord) -> RoutingDecisionRow {
    let run_id = record.run_id.as_ref().and_then(|rid| match &rid.key {
        surrealdb::types::RecordIdKey::String(value) => Some(value.clone()),
        surrealdb::types::RecordIdKey::Uuid(value) => Some(value.to_string()),
        surrealdb::types::RecordIdKey::Number(value) => Some(value.to_string()),
        other => Some(serde_json::to_string(other).unwrap_or_default()),
    });
    let parent_run_id = record.parent_run_id.as_ref().and_then(|rid| match &rid.key {
        surrealdb::types::RecordIdKey::String(value) => Some(value.clone()),
        surrealdb::types::RecordIdKey::Uuid(value) => Some(value.to_string()),
        surrealdb::types::RecordIdKey::Number(value) => Some(value.to_string()),
        other => Some(serde_json::to_string(other).unwrap_or_default()),
    });
    RoutingDecisionRow {
        id: record.record_id,
        run_id,
        parent_run_id,
        task_digest: record.task_digest,
        required_capabilities: serde_json::from_str(&record.required_capabilities).unwrap_or_default(),
        candidates: serde_json::from_str(&record.candidates_json).unwrap_or_default(),
        selected_bot_id: record.selected_bot_id,
        selected_bot_name: record.selected_bot_name,
        method: RoutingMethod::parse(&record.method).unwrap_or(RoutingMethod::Rejected),
        reason: record.reason,
        created_at: record.created_at.to_string(),
    }
}

#[derive(Clone)]
pub struct SurrealRoutingRepository {
    core: SurrealCoreStore,
    owner_id: String,
}

impl SurrealRoutingRepository {
    pub fn new(core: SurrealCoreStore, owner_id: impl Into<String>) -> Self {
        Self {
            core,
            owner_id: owner_id.into(),
        }
    }
}

#[async_trait]
impl RoutingRepository for SurrealRoutingRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn RoutingRepository> {
        Arc::new(Self::new(self.core.clone(), owner_id))
    }

    async fn record_routing_decision(&self, decision: RoutingDecision) -> Result<String> {
        self.core
            .record_routing_decision(&decision, &self.owner_id)
            .await
            .map_err(storage)
    }

    async fn list_routing_decisions(&self, limit: usize) -> Result<Vec<RoutingDecisionRow>> {
        let records: Vec<RoutingDecisionRecord> = self
            .core
            .list_routing_decisions(&self.owner_id, limit)
            .await
            .map_err(storage)?;
        Ok(records.into_iter().map(row_to_decision).collect())
    }
}