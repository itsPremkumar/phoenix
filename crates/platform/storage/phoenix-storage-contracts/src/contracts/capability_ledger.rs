use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

pub const MAX_COLLECTION_LEN: usize = 64;

pub const MAX_RECORD_ID_LEN: usize = 200;

pub const DEFAULT_LIST_LIMIT: usize = 100;

pub const MAX_LIST_LIMIT: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedgerRecord {
    pub collection: String,
    pub record_id: String,
    pub owner_id: String,
    pub state: String,
    pub version: u64,
    pub body: Value,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedgerEvent {
    pub event_id: String,
    pub collection: String,
    pub record_id: String,
    pub seq: u64,
    pub kind: String,
    pub body: Value,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecordWithEvents {
    pub record: LedgerRecord,
    pub events: Vec<LedgerEvent>,
}

pub fn validate_collection(collection: &str) -> Result<()> {
    if collection.is_empty() {
        return Err(PhoenixError::Invalid("collection must not be empty".into()));
    }
    if collection.len() > MAX_COLLECTION_LEN {
        return Err(PhoenixError::Invalid(format!(
            "collection `{collection}` exceeds {MAX_COLLECTION_LEN} bytes"
        )));
    }
    let Some(first) = collection.chars().next() else {
        return Err(PhoenixError::Invalid("collection must not be empty".into()));
    };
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

pub fn clamp_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(DEFAULT_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT)
}

/// Clamp a caller page before it becomes SQL bindings: `limit` to the shared
/// list bounds and `offset` to a non-negative `i64`. Repositories bind the
/// result to `LIMIT $limit START $offset` so a client can never request an
/// unbounded read.
pub fn page_bounds(limit: usize, offset: usize) -> (i64, i64) {
    (
        clamp_limit(Some(limit)) as i64,
        offset.min(i64::MAX as usize) as i64,
    )
}

#[async_trait]
pub trait CapabilityLedger: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn CapabilityLedger>;
    async fn put(
        &self,
        collection: &str,
        record_id: &str,
        state: &str,
        body: Value,
        expected_version: Option<u64>,
    ) -> Result<LedgerRecord>;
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
    async fn get(&self, collection: &str, record_id: &str) -> Result<Option<LedgerRecord>>;
    async fn list(
        &self,
        collection: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<LedgerRecord>>;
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
                record
                    .body
                    .get("thread_id")
                    .and_then(serde_json::Value::as_str)
                    == Some(thread_id)
            })
            .take(clamp_limit(Some(limit)))
            .collect())
    }
    async fn delete(&self, collection: &str, record_id: &str) -> Result<bool>;
    async fn append_event(
        &self,
        collection: &str,
        record_id: &str,
        kind: &str,
        body: Value,
    ) -> Result<LedgerEvent>;
    async fn events(
        &self,
        collection: &str,
        record_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<LedgerEvent>>;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_collection_is_rejected_before_the_first_char() {
        assert!(matches!(
            validate_collection(""),
            Err(PhoenixError::Invalid(_))
        ));
        assert!(matches!(validate_collection("a"), Ok(())));
    }
}
