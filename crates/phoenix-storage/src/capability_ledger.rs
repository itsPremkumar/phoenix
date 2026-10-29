//! The durable capability ledger.
//!
//! Every capability surface added for Alpha frontend parity (completion scopes,
//! enterprise RFC/release flow, harness bundles, perpetual project loops, subagent
//! batches, apex sessions, kanban boards, arena runs, model discovery and the rest)
//! persists through **this one contract**. It is a small, owner-scoped document
//! store with optimistic concurrency and an append-only event journal per record.
//!
//! Why a ledger rather than one trait per capability:
//!
//! * The capability surfaces differ in *behaviour*, not in *storage shape*. Each one
//!   is a named collection of records with a state, a monotonic version and a body.
//!   Repeating twenty near-identical traits would multiply the adapter surface
//!   without adding a single guarantee.
//! * The guarantees that matter are uniform: owner isolation, optimistic concurrency
//!   (`expected_version`), monotonic per-record event sequence, and durability in
//!   SurrealDB. Those live here once.
//! * `collection` is validated, so a typo cannot silently create a parallel namespace.
//!
//! The SurrealDB adapter is the only implementation, per the storage rule in
//! `phoenix-storage-surrealdb`'s crate docs: a capability with no SurrealDB adapter
//! fails closed instead of quietly landing in a second store.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

/// Longest accepted collection name.
pub const MAX_COLLECTION_LEN: usize = 64;
/// Longest accepted record id.
pub const MAX_RECORD_ID_LEN: usize = 200;
/// Default page size for [`CapabilityLedger::list`].
pub const DEFAULT_LIST_LIMIT: usize = 100;
/// Hard ceiling for [`CapabilityLedger::list`], so one caller cannot scan a collection.
pub const MAX_LIST_LIMIT: usize = 500;

/// One durable capability record.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedgerRecord {
    /// Logical collection, for example `completion_scope` or `enterprise_rfc`.
    pub collection: String,
    /// Caller-supplied identifier, unique per collection and owner.
    pub record_id: String,
    /// Owner the record belongs to.
    pub owner_id: String,
    /// Lifecycle state. Meaning is defined by the owning capability.
    pub state: String,
    /// Monotonic version, starting at 1 and incremented on every successful write.
    pub version: u64,
    /// The capability payload.
    pub body: Value,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 timestamp of the last write.
    pub updated_at: String,
}

/// One entry in a record's append-only journal.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedgerEvent {
    /// Stable event id (`capability_event:<uuid>`).
    pub event_id: String,
    /// Collection of the record this event belongs to.
    pub collection: String,
    /// Record this event belongs to.
    pub record_id: String,
    /// Per-record sequence, starting at 1.
    pub seq: u64,
    /// Event kind, for example `state_changed` or `gate_recorded`.
    pub kind: String,
    /// Event payload.
    pub body: Value,
    /// ISO-8601 timestamp.
    pub at: String,
}

/// An event returned with the record it describes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecordWithEvents {
    /// The record.
    pub record: LedgerRecord,
    /// Its journal, oldest first.
    pub events: Vec<LedgerEvent>,
}
/// Reject collection names that could collide or escape the namespace.
pub fn validate_collection(collection: &str) -> Result<()> {
    if collection.is_empty() {
        return Err(PhoenixError::Invalid("collection must not be empty".into()));
    }
    if collection.len() > MAX_COLLECTION_LEN {
        return Err(PhoenixError::Invalid(format!(
            "collection `{collection}` exceeds {MAX_COLLECTION_LEN} bytes"
        )));
    }
    let mut chars = collection.chars();
    let first = chars.next().expect("non-empty is checked above");
    if !(first.is_ascii_lowercase() || first == '_') {
        return Err(PhoenixError::Invalid(format!(
            "collection `{collection}` must start with a lowercase letter or underscore"
        )));
    }
    if !collection
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(PhoenixError::Invalid(format!(
            "collection `{collection}` may only contain lowercase letters, digits and underscores"
        )));
    }
    Ok(())
}

/// Reject record ids carrying control characters or path separators.
pub fn validate_record_id(record_id: &str) -> Result<()> {
    if record_id.trim().is_empty() {
        return Err(PhoenixError::Invalid("record_id must not be empty".into()));
    }
    if record_id.len() > MAX_RECORD_ID_LEN {
        return Err(PhoenixError::Invalid(format!(
            "record_id exceeds {MAX_RECORD_ID_LEN} bytes"
        )));
    }
    if record_id
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | '?' | '#'))
    {
        return Err(PhoenixError::Invalid(format!(
            "record_id `{record_id}` contains a forbidden character"
        )));
    }
    Ok(())
}

/// Clamp a caller-supplied page size into the supported range.
pub fn clamp_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT)
}

/// Owner-bound durable ledger for capability records and their journals.
#[async_trait]
pub trait CapabilityLedger: Send + Sync {
    /// Return an owner-scoped view of this ledger.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn CapabilityLedger>;

    /// Create or replace a record.
    ///
    /// `expected_version` is the optimistic-concurrency guard: `None` accepts any
    /// current version (insert-or-update), `Some(0)` requires that the record does
    /// not exist yet, and `Some(n)` requires version `n`.
    async fn put(
        &self,
        collection: &str,
        record_id: &str,
        state: &str,
        body: Value,
        expected_version: Option<u64>,
    ) -> Result<LedgerRecord>;

    /// Persist a record transition together with its journal event.
    ///
    /// Adapters with transaction support should override this method so neither
    /// half can commit alone. The default preserves compatibility for adapters
    /// that cannot transact, but is deliberately not atomic.
    async fn put_and_append_event(
        &self,
        collection: &str,
        record_id: &str,
        state: &str,
        body: Value,
        expected_version: Option<u64>,
        event_kind: &str,
        event_body: Value,
    ) -> Result<(LedgerRecord, LedgerEvent)> {
        let record = self
            .put(collection, record_id, state, body, expected_version)
            .await?;
        let event = self
            .append_event(collection, record_id, event_kind, event_body)
            .await?;
        Ok((record, event))
    }

    /// Read one record.
    async fn get(&self, collection: &str, record_id: &str) -> Result<Option<LedgerRecord>>;

    /// List records of a collection, newest write first, optionally filtered by state.
    async fn list(
        &self,
        collection: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<LedgerRecord>>;

    /// Privileged, paginated scan used only by internal lifecycle recovery workers.
    /// This bypasses owner scoping and must never be exposed as a caller-facing API.
    /// Adapters that do not support this operation fail closed by default.
    async fn list_all_owners_for_recovery(
        &self,
        _collection: &str,
        _state: &str,
        _offset: usize,
        _limit: usize,
    ) -> Result<Vec<LedgerRecord>> {
        Err(PhoenixError::Unavailable(
            "cross-owner capability recovery scans are unavailable".into(),
        ))
    }

    /// List records for one thread without scanning or truncating records from
    /// other threads. Adapters should query this field at storage level when
    /// possible. The fallback preserves compatibility with simpler adapters.
    async fn list_by_thread_id(
        &self,
        collection: &str,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<LedgerRecord>> {
        let records = self.list(collection, None, MAX_LIST_LIMIT).await?;
        Ok(records
            .into_iter()
            .filter(|record| {
                record.body.get("thread_id").and_then(serde_json::Value::as_str)
                    == Some(thread_id)
            })
            .take(clamp_limit(Some(limit)))
            .collect())
    }

    /// Delete a record. Returns whether it existed.
    async fn delete(&self, collection: &str, record_id: &str) -> Result<bool>;

    /// Append a journal event, allocating the next per-record sequence.
    async fn append_event(
        &self,
        collection: &str,
        record_id: &str,
        kind: &str,
        body: Value,
    ) -> Result<LedgerEvent>;

    /// Read a record's journal after `after_seq`, oldest first.
    async fn events(
        &self,
        collection: &str,
        record_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<LedgerEvent>>;

    /// Append an event and return the updated record together with its journal.
    ///
    /// This is the shape every lifecycle route needs: write, journal, and answer with
    /// the full resource so the frontend never has to re-read.
    async fn record_event(
        &self,
        collection: &str,
        record_id: &str,
        kind: &str,
        body: Value,
    ) -> Result<RecordWithEvents> {
        self.append_event(collection, record_id, kind, body).await?;
        let record = self
            .get(collection, record_id)
            .await?
            .ok_or(PhoenixError::NotFound {
                entity: "capability record",
                id: format!("{collection}/{record_id}"),
            })?;
        let events = self
            .events(collection, record_id, 0, MAX_LIST_LIMIT)
            .await?;
        Ok(RecordWithEvents { record, events })
    }
}
