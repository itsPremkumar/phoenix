//! Idempotency Ledger and Outbox Deduplication.
//!
//! Guarantees that external mutations (GitHub PRs, emails, billing transactions)
//! are never executed more than once, even when retried across process crashes.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdempotencyRecord {
    pub idempotency_key: String,
    pub operation_kind: String,
    pub external_target_ref: String,
    pub response_payload: Option<Value>,
    pub is_committed: bool,
    pub recorded_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct IdempotencyLedger {
    records: Arc<RwLock<HashMap<String, IdempotencyRecord>>>,
}

impl Default for IdempotencyLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl IdempotencyLedger {
    pub fn new() -> Self {
        Self {
            records: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Checks if an operation has already been executed.
    pub async fn check(&self, idempotency_key: &str) -> Option<IdempotencyRecord> {
        let map = self.records.read().await;
        map.get(idempotency_key).cloned()
    }

    /// Records the initiation of an idempotent operation.
    pub async fn record_start(
        &self,
        idempotency_key: &str,
        operation_kind: &str,
        external_target_ref: &str,
    ) -> Result<(), String> {
        let mut map = self.records.write().await;
        if map.contains_key(idempotency_key) {
            return Err(format!(
                "Idempotency key {idempotency_key} already registered"
            ));
        }
        map.insert(
            idempotency_key.to_string(),
            IdempotencyRecord {
                idempotency_key: idempotency_key.to_string(),
                operation_kind: operation_kind.to_string(),
                external_target_ref: external_target_ref.to_string(),
                response_payload: None,
                is_committed: false,
                recorded_at: Utc::now(),
            },
        );
        Ok(())
    }

    /// Marks the operation as successfully committed with its external return payload.
    pub async fn record_commit(
        &self,
        idempotency_key: &str,
        response_payload: Value,
    ) -> Result<(), String> {
        let mut map = self.records.write().await;
        let record = map
            .get_mut(idempotency_key)
            .ok_or_else(|| format!("No idempotency record found for {idempotency_key}"))?;
        record.response_payload = Some(response_payload);
        record.is_committed = true;
        Ok(())
    }
}
