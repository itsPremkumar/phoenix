//! SurrealDB adapter for the durable capability ledger.
//!
//! Two schemafull tables carry every parity capability:
//!
//! * `capability_record` - one row per (owner, collection, record_id), with a
//!   monotonic `version` used for optimistic concurrency.
//! * `capability_event` - the append-only journal, sequenced per record.
//!
//! Both are `CHANGEFEED`, so an operator can replay exactly what a capability did
//! during a run, and both are owner-scoped in every statement: a record cannot be
//! read or written across owners even if an id is guessed.
//!
//! The payload is stored as JSON text (`body_json`). The ledger owns *durability and
//! ordering*, not the shape of each capability's payload; keeping the payload opaque
//! means a capability can evolve its body without a migration, while the fields that
//! must be queryable (`state`, `version`, timestamps) stay first-class columns with
//! indexes.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::capability_ledger::{
    clamp_limit, validate_collection, validate_record_id, CapabilityLedger, LedgerEvent,
    LedgerRecord,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{value, SurrealEngine};
use crate::error::SurrealResult;

#[derive(Debug, Clone, SurrealValue)]
struct CapabilityRecordRow {
    id: RecordId,
    collection: String,
    record_id: String,
    owner_id: String,
    state: String,
    version: i64,
    body_json: String,
    created_at: Datetime,
    updated_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct CapabilityEventRow {
    id: RecordId,
    event_id: String,
    collection: String,
    record_id: String,
    owner_id: String,
    seq: i64,
    kind: String,
    body_json: String,
    at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct MaxSeqRow {
    max_seq: Option<i64>,
}

/// SurrealDB-backed capability ledger.
#[derive(Clone)]
pub struct SurrealCapabilityLedger {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealCapabilityLedger {
    /// Build a ledger bound to one owner.
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn conflict(expected: u64, actual: Option<u64>) -> PhoenixError {
        PhoenixError::Invalid(format!(
            "version_conflict: expected version {expected}, found {}",
            actual.map(|v| v.to_string()).unwrap_or_else(|| "none".into())
        ))
    }

    fn record(row: CapabilityRecordRow) -> Result<LedgerRecord> {
        let body = serde_json::from_str(&row.body_json).map_err(|error| {
            PhoenixError::Storage(format!("capability record body is not JSON: {error}"))
        })?;
        Ok(LedgerRecord {
            collection: row.collection,
            record_id: row.record_id,
            owner_id: row.owner_id,
            state: row.state,
            version: row.version.max(0) as u64,
            body,
            created_at: row.created_at.to_string(),
            updated_at: row.updated_at.to_string(),
        })
    }

    fn event(row: CapabilityEventRow) -> Result<LedgerEvent> {
        let body = serde_json::from_str(&row.body_json).map_err(|error| {
            PhoenixError::Storage(format!("capability event body is not JSON: {error}"))
        })?;
        Ok(LedgerEvent {
            event_id: row.event_id,
            collection: row.collection,
            record_id: row.record_id,
            seq: row.seq.max(0) as u64,
            kind: row.kind,
            body,
            at: row.at.to_string(),
        })
    }
}
#[async_trait]
impl CapabilityLedger for SurrealCapabilityLedger {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn CapabilityLedger> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn put(
        &self,
        collection: &str,
        record_id: &str,
        state: &str,
        body: serde_json::Value,
        expected_version: Option<u64>,
    ) -> Result<LedgerRecord> {
        validate_collection(collection)?;
        validate_record_id(record_id)?;
        if state.trim().is_empty() {
            return Err(PhoenixError::Invalid("state must not be empty".into()));
        }
        let body_json = serde_json::to_string(&body)
            .map_err(|error| PhoenixError::Invalid(format!("body is not serialisable: {error}")))?;
        match self.get(collection, record_id).await? {
            None => {
                if let Some(expected) = expected_version {
                    if expected != 0 {
                        return Err(Self::conflict(expected, None));
                    }
                }
                let row: Vec<CapabilityRecordRow> = self
                    .engine
                    .query_with(
                        r#"
                        CREATE type::record('capability_record', $rid) CONTENT {
                            collection: $collection,
                            record_id: $record_id,
                            owner_id: $owner,
                            state: $state,
                            version: 1,
                            body_json: $body,
                            created_at: time::now(),
                            updated_at: time::now()
                        } RETURN AFTER;
                        "#,
                        vec![
                            ("rid", value(phoenix_core::EventId::new().to_string())),
                            ("collection", value(collection.to_owned())),
                            ("record_id", value(record_id.to_owned())),
                            ("owner", value(self.owner_id.clone())),
                            ("state", value(state.to_owned())),
                            ("body", value(body_json)),
                        ],
                    )
                    .await
                    .map_err(Self::storage)?;
                row.into_iter()
                    .next()
                    .map(Self::record)
                    .transpose()?
                    .ok_or_else(|| {
                        PhoenixError::Storage("capability record create returned no row".into())
                    })
            }
            Some(existing) => {
                if let Some(expected) = expected_version {
                    if expected != existing.version {
                        return Err(Self::conflict(expected, Some(existing.version)));
                    }
                }
                let next = existing.version.saturating_add(1);
                let row: Vec<CapabilityRecordRow> = self
                    .engine
                    .query_with(
                        r#"
                        UPDATE capability_record SET
                            state = $state,
                            body_json = $body,
                            version = $next,
                            updated_at = time::now()
                        WHERE owner_id = $owner
                          AND collection = $collection
                          AND record_id = $record_id
                          AND version = $current
                        RETURN AFTER;
                        "#,
                        vec![
                            ("state", value(state.to_owned())),
                            ("body", value(body_json)),
                            ("next", value(next as i64)),
                            ("current", value(existing.version as i64)),
                            ("owner", value(self.owner_id.clone())),
                            ("collection", value(collection.to_owned())),
                            ("record_id", value(record_id.to_owned())),
                        ],
                    )
                    .await
                    .map_err(Self::storage)?;
                match row.into_iter().next() {
                    Some(row) => Self::record(row),
                    None => Err(Self::conflict(next, None)),
                }
            }
        }
    }

    async fn get(&self, collection: &str, record_id: &str) -> Result<Option<LedgerRecord>> {
        validate_collection(collection)?;
        validate_record_id(record_id)?;
        let rows: Vec<CapabilityRecordRow> = self
            .engine
            .query_with(
                r#"
                SELECT * FROM capability_record
                WHERE owner_id = $owner
                  AND collection = $collection
                  AND record_id = $record_id
                LIMIT 1;
                "#,
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("collection", value(collection.to_owned())),
                    ("record_id", value(record_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter().next().map(Self::record).transpose()
    }

    async fn list(
        &self,
        collection: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<LedgerRecord>> {
        validate_collection(collection)?;
        let limit = clamp_limit(Some(limit)) as i64;
        let rows: Vec<CapabilityRecordRow> = match state {
            Some(state) => {
                self.engine
                    .query_with(
                        r#"
                        SELECT * FROM capability_record
                        WHERE owner_id = $owner
                          AND collection = $collection
                          AND state = $state
                        ORDER BY updated_at DESC
                        LIMIT $limit;
                        "#,
                        vec![
                            ("owner", value(self.owner_id.clone())),
                            ("collection", value(collection.to_owned())),
                            ("state", value(state.to_owned())),
                            ("limit", value(limit)),
                        ],
                    )
                    .await
                    .map_err(Self::storage)?
            }
            None => {
                self.engine
                    .query_with(
                        r#"
                        SELECT * FROM capability_record
                        WHERE owner_id = $owner
                          AND collection = $collection
                        ORDER BY updated_at DESC
                        LIMIT $limit;
                        "#,
                        vec![
                            ("owner", value(self.owner_id.clone())),
                            ("collection", value(collection.to_owned())),
                            ("limit", value(limit)),
                        ],
                    )
                    .await
                    .map_err(Self::storage)?
            }
        };
        rows.into_iter().map(Self::record).collect()
    }

    async fn delete(&self, collection: &str, record_id: &str) -> Result<bool> {
        validate_collection(collection)?;
        validate_record_id(record_id)?;
        let rows: Vec<CapabilityRecordRow> = self
            .engine
            .query_with(
                r#"
                DELETE capability_record
                WHERE owner_id = $owner
                  AND collection = $collection
                  AND record_id = $record_id
                RETURN BEFORE;
                "#,
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("collection", value(collection.to_owned())),
                    ("record_id", value(record_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }
    async fn append_event(
        &self,
        collection: &str,
        record_id: &str,
        kind: &str,
        body: serde_json::Value,
    ) -> Result<LedgerEvent> {
        validate_collection(collection)?;
        validate_record_id(record_id)?;
        if kind.trim().is_empty() {
            return Err(PhoenixError::Invalid("event kind must not be empty".into()));
        }
        let body_json = serde_json::to_string(&body)
            .map_err(|error| PhoenixError::Invalid(format!("body is not serialisable: {error}")))?;
        // The sequence is allocated by reading the current maximum and writing the next
        // value. Two concurrent appends can pick the same number; the UNIQUE index on
        // (owner, collection, record_id, seq) rejects the loser, and we retry with the
        // freshly observed maximum. Three attempts cover realistic contention without
        // spinning.
        let mut last_error: Option<PhoenixError> = None;
        for _ in 0..3 {
            let max: Vec<MaxSeqRow> = self
                .engine
                .query_with(
                    r#"
                    SELECT math::max(seq) AS max_seq FROM capability_event
                    WHERE owner_id = $owner
                      AND collection = $collection
                      AND record_id = $record_id
                    GROUP ALL;
                    "#,
                    vec![
                        ("owner", value(self.owner_id.clone())),
                        ("collection", value(collection.to_owned())),
                        ("record_id", value(record_id.to_owned())),
                    ],
                )
                .await
                .map_err(Self::storage)?;
            let next = max
                .first()
                .and_then(|row| row.max_seq)
                .unwrap_or(0)
                .saturating_add(1);
            let attempt: SurrealResult<Vec<CapabilityEventRow>> = self
                .engine
                .query_with(
                    r#"
                    CREATE type::record('capability_event', $rid) CONTENT {
                        event_id: $event_id,
                        collection: $collection,
                        record_id: $record_id,
                        owner_id: $owner,
                        seq: $seq,
                        kind: $kind,
                        body_json: $body,
                        at: time::now()
                    } RETURN AFTER;
                    "#,
                    vec![
                        (
                            "rid",
                            value(phoenix_core::EventId::new().to_string()),
                        ),
                        (
                            "event_id",
                            value(phoenix_core::EventId::new().to_string()),
                        ),
                        ("collection", value(collection.to_owned())),
                        ("record_id", value(record_id.to_owned())),
                        ("owner", value(self.owner_id.clone())),
                        ("seq", value(next)),
                        ("kind", value(kind.to_owned())),
                        ("body", value(body_json.clone())),
                    ],
                )
                .await;
            match attempt {
                Ok(rows) => {
                    return rows
                        .into_iter()
                        .next()
                        .map(Self::event)
                        .transpose()?
                        .ok_or_else(|| {
                            PhoenixError::Storage("capability event create returned no row".into())
                        });
                }
                Err(error) => last_error = Some(Self::storage(error)),
            }
        }
        Err(last_error
            .unwrap_or_else(|| PhoenixError::Storage("capability event could not be written".into())))
    }

    async fn events(
        &self,
        collection: &str,
        record_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<LedgerEvent>> {
        validate_collection(collection)?;
        validate_record_id(record_id)?;
        let rows: Vec<CapabilityEventRow> = self
            .engine
            .query_with(
                r#"
                SELECT * FROM capability_event
                WHERE owner_id = $owner
                  AND collection = $collection
                  AND record_id = $record_id
                  AND seq > $after
                ORDER BY seq ASC
                LIMIT $limit;
                "#,
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("collection", value(collection.to_owned())),
                    ("record_id", value(record_id.to_owned())),
                    ("after", value(after_seq as i64)),
                    ("limit", value(clamp_limit(Some(limit)) as i64)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        rows.into_iter().map(Self::event).collect()
    }
}