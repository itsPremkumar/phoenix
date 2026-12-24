use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

use phoenix_surreal_engine::{value, SurrealEngine, LOCAL_OWNER_SCOPE};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use super::checkpoint::DurableProjection;

/// Rows per keyset page when the idempotency projection is rebuilt.
const IDEMPOTENCY_LOAD_PAGE_SIZE: usize = 500;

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

fn row_id(owner_id: &str, key: &str) -> String {
    format!("{owner_id}::{key}")
}

/// The in-memory ledger is a projection of `persistence_idempotency`.
/// The optional `SurrealEngine` handle is not `Debug`, so `Debug` is
/// implemented manually as a non-exhaustive summary.
#[derive(Clone)]
pub struct IdempotencyLedger {
    durable: DurableProjection<IdempotencyRecord>,
    records: Arc<RwLock<HashMap<String, IdempotencyRecord>>>,
    #[cfg(test)]
    fail_persist: bool,
}

impl std::fmt::Debug for IdempotencyLedger {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("IdempotencyLedger")
            .field("owner_id", &self.durable.owner_id())
            .finish_non_exhaustive()
    }
}

impl Default for IdempotencyLedger {
    fn default() -> Self {
        Self::new()
    }
}

impl IdempotencyLedger {
    #[must_use]
    pub fn new() -> Self {
        Self::with_owner(None, LOCAL_OWNER_SCOPE)
    }

    pub fn with_engine(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self::with_owner(Some(engine), owner_id)
    }

    fn with_owner(engine: Option<SurrealEngine>, owner_id: impl Into<String>) -> Self {
        Self {
            durable: DurableProjection::new(
                engine,
                owner_id,
                |owner_id: &str, record: &IdempotencyRecord| {
                    row_id(owner_id, &record.idempotency_key)
                },
            ),
            records: Arc::new(RwLock::new(HashMap::new())),
            #[cfg(test)]
            fail_persist: false,
        }
    }

    fn row_id(&self, key: &str) -> String {
        row_id(self.durable.owner_id(), key)
    }

    async fn persist(&self, record: &IdempotencyRecord) -> Result<(), String> {
        #[cfg(test)]
        {
            if self.fail_persist {
                return Err("injected idempotency persist failure".into());
            }
        }
        let payload = serde_json::to_string(&record)
            .map_err(|error| format!("cannot encode idempotency record: {error}"))?;
        let recorded_at: Datetime = record
            .recorded_at
            .to_rfc3339()
            .parse()
            .map_err(|error| format!("invalid idempotency timestamp: {error}"))?;
        let row = IdempotencyRow {
            id: RecordId::new(
                "persistence_idempotency",
                self.row_id(&record.idempotency_key).as_str(),
            ),
            record_id: self.row_id(&record.idempotency_key),
            owner_id: self.durable.owner_id().to_string(),
            idempotency_key: record.idempotency_key.clone(),
            payload,
            is_committed: record.is_committed,
            recorded_at,
        };
        // `check_durable` and the caller's map lock never re-enter here.
        self.durable
            .persist_first(record, move |engine, key| async move {
                let mut row = row;
                row.id = RecordId::new("persistence_idempotency", key.as_str());
                row.record_id = key;
                let persisted: Option<IdempotencyRow> = engine
                    .db()
                    .upsert(row.id.clone())
                    .content(row)
                    .await
                    .map_err(|error| format!("cannot persist idempotency record: {error}"))?;
                drop(persisted);
                Ok(())
            })
            .await
    }

    /// One bounded keyset page of durable idempotency rows ordered by `record_id`.
    ///
    /// `load` drains it so the ledger is rebuilt from bounded statements while
    /// the public `load` result stays unchanged.
    async fn load_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
    ) -> std::result::Result<(Vec<IdempotencyRow>, Option<String>), String> {
        let Some(engine) = self.durable.engine() else {
            return Ok((Vec::new(), None));
        };
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement =
            String::from("SELECT * FROM persistence_idempotency WHERE owner_id = $owner");
        let mut bindings = vec![
            ("owner", value(self.durable.owner_id())),
            ("limit", value(fetch as i64)),
        ];
        if let Some(cursor) = cursor {
            statement.push_str(" AND record_id > $cursor");
            bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows: Vec<IdempotencyRow> = engine
            .query_with(&statement, bindings)
            .await
            .map_err(|error| format!("cannot load idempotency ledger: {error}"))?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    pub async fn load(&self) -> std::result::Result<usize, String> {
        if self.durable.engine().is_none() {
            return Ok(0);
        }
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .load_page(cursor.as_deref(), IDEMPOTENCY_LOAD_PAGE_SIZE)
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let mut loaded = 0;
        let mut map = self.records.write().await;
        for row in rows {
            let record: IdempotencyRecord =
                serde_json::from_str(&row.payload).map_err(|error| {
                    format!(
                        "cannot decode idempotency record {}: {error}",
                        row.record_id
                    )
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
    ///
    /// # Errors
    ///
    /// Returns an error when the durable query fails or the stored payload
    /// cannot be decoded.
    pub async fn check_durable(
        &self,
        idempotency_key: &str,
    ) -> Result<Option<IdempotencyRecord>, String> {
        // The caller may already hold the projection's write lock; never
        // re-enter it here. Callers without an engine use `check` directly.
        let Some(engine) = self.durable.engine() else {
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
                    ("owner", value(self.durable.owner_id())),
                ],
            )
            .await
            .map_err(|error| format!("cannot read idempotency record: {error}"))?;
        match rows.pop() {
            Some(row) => Ok(Some(serde_json::from_str(&row.payload).map_err(
                |error| format!("cannot decode idempotency record: {error}"),
            )?)),
            None => Ok(None),
        }
    }

    /// Register a new operation and persist it before it becomes visible.
    ///
    /// # Errors
    ///
    /// Returns an error when the key is already registered or the durable
    /// write fails.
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
        if self.durable.engine().is_some() {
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

    /// Mark a registered operation committed and persist its response payload.
    ///
    /// # Errors
    ///
    /// Returns an error when the key is unknown or the durable write fails; in
    /// both cases the projection keeps the previous uncommitted record.
    pub async fn record_commit(
        &self,
        idempotency_key: &str,
        response_payload: Value,
    ) -> Result<(), String> {
        let mut map = self.records.write().await;
        // Work on a clone: the durable row must be written before the
        // projection is changed. If persist fails, the projection keeps the
        // previous (uncommitted) record so recovery cannot skip a side effect
        // that never committed.
        let mut record = map
            .get(idempotency_key)
            .cloned()
            .ok_or_else(|| format!("No idempotency record found for {idempotency_key}"))?;
        record.response_payload = Some(response_payload);
        record.is_committed = true;
        self.persist(&record).await?;
        map.insert(idempotency_key.to_string(), record);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn committed_idempotency_records_survive_a_new_projection() {
        let engine = SurrealEngine::open_isolated()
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
        assert_eq!(
            record.response_payload,
            Some(serde_json::json!({"ok": true}))
        );
    }

    /// Task 10: `load` used to read every durable ledger row in one SELECT. 120
    /// rows at page size 50 must take exactly three bounded pages, every row
    /// once, and the full `load` must still return all of them.
    #[tokio::test]
    async fn idempotency_load_is_paged_and_walks_every_row_once() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("engine opens with the durability migration");
        let write = IdempotencyLedger::with_engine(engine.clone(), "owner-a");
        for n in 0..120 {
            write
                .record_start(&format!("key-{n:03}"), "email", "target")
                .await
                .expect("idempotency record persists");
        }

        let read = IdempotencyLedger::with_engine(engine, "owner-a");
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let (page, next) = read
                .load_page(cursor.as_deref(), 50)
                .await
                .expect("page loads");
            assert!(page.len() <= 50, "page {pages} exceeded the 50-row limit");
            pages += 1;
            seen.extend(page.into_iter().map(|row| row.record_id));
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(pages, 3, "120 rows at 50 per page is exactly three pages");
        assert_eq!(seen.len(), 120);
        let unique: std::collections::HashSet<&String> = seen.iter().collect();
        assert_eq!(unique.len(), 120, "no row is returned by two pages");
        assert_eq!(read.load().await.expect("full load"), 120);
    }

    #[tokio::test]
    async fn failed_commit_persist_leaves_the_projection_uncommitted() {
        let mut ledger = IdempotencyLedger::new();
        ledger
            .record_start("key-injected", "email", "target")
            .await
            .expect("in-memory start succeeds");

        ledger.fail_persist = true;
        assert!(ledger
            .record_commit("key-injected", serde_json::json!({"ok": true}))
            .await
            .is_err());

        let record = ledger
            .check("key-injected")
            .await
            .expect("record remains in the projection");
        assert!(
            !record.is_committed,
            "a failed persist must not mark the record committed in memory"
        );
        assert_eq!(
            record.response_payload, None,
            "a failed persist must not expose the response payload"
        );

        ledger.fail_persist = false;
        ledger
            .record_commit("key-injected", serde_json::json!({"ok": true}))
            .await
            .expect("retry succeeds once persistence works");
        let record = ledger.check("key-injected").await.expect("record present");
        assert!(record.is_committed);
    }

    #[tokio::test]
    async fn two_owners_derive_distinct_idempotency_keys() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let owner_a = IdempotencyLedger::with_engine(engine.clone(), "owner-a");
        let owner_b = IdempotencyLedger::with_engine(engine.clone(), "owner-b");
        owner_a
            .record_start("shared-key", "email", "target-a")
            .await
            .expect("owner-a start");
        owner_b
            .record_start("shared-key", "email", "target-b")
            .await
            .expect("owner-b start is not an owner-a replay");
        assert_eq!(owner_a.load().await.expect("owner-a load"), 1);
        assert_eq!(owner_b.load().await.expect("owner-b load"), 1);
        assert_eq!(
            owner_a
                .check("shared-key")
                .await
                .unwrap()
                .external_target_ref,
            "target-a"
        );
        assert_eq!(
            owner_b
                .check("shared-key")
                .await
                .unwrap()
                .external_target_ref,
            "target-b"
        );
        assert_eq!(
            owner_a
                .durable
                .derive_key(&owner_a.check("shared-key").await.unwrap()),
            "owner-a::shared-key"
        );
        drop(engine);
    }
}
