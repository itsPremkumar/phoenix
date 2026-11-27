use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use phoenix_surreal_engine::{value, SurrealEngine, LOCAL_OWNER_SCOPE};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdempotencyRecord {
    pub idempotency_key: String,
    pub operation_kind: String,
    pub external_target_ref: String,
    pub response_payload: Option<Value>,
    pub is_committed: bool,
    pub recorded_at: DateTime<Utc>,
}

#[derive(Clone, SurrealValue)]
struct IdempotencyRow {
    id: RecordId,
    record_id: String,
    owner_id: String,
    idempotency_key: String,
    payload: String,
    is_committed: bool,
    recorded_at: Datetime,
}

/// The in-memory ledger is a projection of `persistence_idempotency`.
/// No `Debug` derive: the optional `SurrealEngine` handle is not `Debug`.
#[derive(Clone)]
pub struct IdempotencyLedger {
    engine: Option<SurrealEngine>,
    owner_id: String,
    records: Arc<RwLock<HashMap<String, IdempotencyRecord>>>,
}

impl Default for IdempotencyLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl IdempotencyLedger {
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
            records: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    fn row_id(&self, key: &str) -> String {
        format!("{}::{}", self.owner_id, key)
    }

    async fn persist(&self, record: &IdempotencyRecord) -> std::result::Result<(), String> {
        let Some(engine) = &self.engine else {
            return Ok(());
        };
        let key = self.row_id(&record.idempotency_key);
        let payload = serde_json::to_string(&record)
            .map_err(|error| format!("cannot encode idempotency record: {error}"))?;
        let recorded_at: Datetime = record
            .recorded_at
            .to_rfc3339()
            .parse()
            .map_err(|error| format!("invalid idempotency timestamp: {error}"))?;
        let row = IdempotencyRow {
            id: RecordId::new("persistence_idempotency", key.as_str()),
            record_id: key,
            owner_id: self.owner_id.clone(),
            idempotency_key: record.idempotency_key.clone(),
            payload,
            is_committed: record.is_committed,
            recorded_at,
        };
        let _: Option<IdempotencyRow> = engine
            .db()
            .upsert(row.id.clone())
            .content(row)
            .await
            .map_err(|error| format!("cannot persist idempotency record: {error}"))?;
        Ok(())
    }

    pub async fn load(&self) -> std::result::Result<usize, String> {
        let Some(engine) = &self.engine else {
            return Ok(0);
        };
        let rows: Vec<IdempotencyRow> = engine
            .query_with(
                "SELECT * FROM persistence_idempotency WHERE owner_id = $owner;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(|error| format!("cannot load idempotency ledger: {error}"))?;
        let mut loaded = 0;
        let mut map = self.records.write().await;
        for row in rows {
            let record: IdempotencyRecord = serde_json::from_str(&row.payload).map_err(|error| {
                format!("cannot decode idempotency record {}: {error}", row.record_id)
            })?;
            map.insert(record.idempotency_key.clone(), record);
            loaded += 1;
        }
        Ok(loaded)
    }

    pub async fn check(&self, idempotency_key: &str) -> Option<IdempotencyRecord> {
        let map = self.records.read().await;
        map.get(idempotency_key).cloned()
    }

    /// Durable variant of `check`, used by callers that cannot tolerate a
    /// stale projection after a restart.
    pub async fn check_durable(
        &self,
        idempotency_key: &str,
    ) -> std::result::Result<Option<IdempotencyRecord>, String> {
        // The caller may already hold the projection's write lock; never
        // re-enter it here. Callers without an engine use `check` directly.
        let Some(engine) = &self.engine else {
            return Ok(None);
        };
        let mut rows: Vec<IdempotencyRow> = engine
            .query_with(
                "SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;",
                vec![
                    (
                        "id",
                        value(RecordId::new(
                            "persistence_idempotency",
                            self.row_id(idempotency_key).as_str(),
                        )),
                    ),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(|error| format!("cannot read idempotency record: {error}"))?;
        match rows.pop() {
            Some(row) => Ok(Some(
                serde_json::from_str(&row.payload)
                    .map_err(|error| format!("cannot decode idempotency record: {error}"))?,
            )),
            None => Ok(None),
        }
    }

    pub async fn record_start(
        &self,
        idempotency_key: &str,
        operation_kind: &str,
        external_target_ref: &str,
    ) -> std::result::Result<(), String> {
        let mut map = self.records.write().await;
        if map.contains_key(idempotency_key) {
            return Err(format!(
                "Idempotency key {idempotency_key} already registered"
            ));
        }
        if self.engine.is_some() {
            if let Some(existing) = self.check_durable(idempotency_key).await? {
                map.insert(existing.idempotency_key.clone(), existing);
                return Err(format!(
                    "Idempotency key {idempotency_key} already registered"
                ));
            }
        }
        let record = IdempotencyRecord {
            idempotency_key: idempotency_key.to_string(),
            operation_kind: operation_kind.to_string(),
            external_target_ref: external_target_ref.to_string(),
            response_payload: None,
            is_committed: false,
            recorded_at: Utc::now(),
        };
        self.persist(&record).await?;
        map.insert(idempotency_key.to_string(), record);
        Ok(())
    }

    pub async fn record_commit(
        &self,
        idempotency_key: &str,
        response_payload: Value,
    ) -> std::result::Result<(), String> {
        let mut map = self.records.write().await;
        let record = map
            .get_mut(idempotency_key)
            .ok_or_else(|| format!("No idempotency record found for {idempotency_key}"))?;
        record.response_payload = Some(response_payload);
        record.is_committed = true;
        self.persist(record).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn committed_idempotency_records_survive_a_new_projection() {
        let engine = SurrealEngine::open_in_memory()
            .await
            .expect("engine opens with the durability migration");
        let write = IdempotencyLedger::with_engine(engine.clone(), "owner-a");
        write
            .record_start("key-1", "email", "target-1")
            .await
            .expect("start persists");
        write
            .record_commit("key-1", serde_json::json!({"ok": true}))
            .await
            .expect("commit persists");
        assert!(write
            .record_start("key-1", "email", "target-1")
            .await
            .is_err());

        let read = IdempotencyLedger::with_engine(engine, "owner-a");
        assert_eq!(read.load().await.expect("load succeeds"), 1);
        let record = read.check("key-1").await.expect("record reloaded");
        assert!(record.is_committed);
        assert_eq!(record.response_payload, Some(serde_json::json!({"ok": true})));
    }
}
