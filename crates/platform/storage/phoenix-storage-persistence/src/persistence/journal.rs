use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Mutex;

use phoenix_surreal_engine::{value, SurrealEngine, LOCAL_OWNER_SCOPE};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use super::checkpoint::DurableProjection;

/// Rows per keyset page when the journal projection is rebuilt from durable rows.
const JOURNAL_LOAD_PAGE_SIZE: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntry {
    pub entry_id: String,
    pub run_id: String,
    pub task_id: String,
    pub sequence_number: u64,
    pub transition_type: String,
    pub details: Value,
    pub timestamp: DateTime<Utc>,
}

#[derive(Clone, SurrealValue)]
struct JournalRow {
    id: RecordId,
    record_id: String,
    owner_id: String,
    run_id: String,
    sequence_number: i64,
    payload: String,
    created_at: Datetime,
}

/// The in-memory entry list is a projection of `persistence_journal`.
/// The optional `SurrealEngine` handle is not `Debug`, so `Debug` is
/// implemented manually as a non-exhaustive summary.
#[derive(Clone)]
pub struct ExecutionJournal {
    durable: DurableProjection<JournalEntry>,
    entries: Arc<Mutex<Vec<JournalEntry>>>,
    #[cfg(test)]
    fail_persist: bool,
}

impl std::fmt::Debug for ExecutionJournal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ExecutionJournal")
            .field("owner_id", &self.durable.owner_id())
            .finish_non_exhaustive()
    }
}

impl Default for ExecutionJournal {
    fn default() -> Self {
        Self::new()
    }
}

impl ExecutionJournal {
    #[must_use]
    pub fn new() -> Self {
        Self::with_owner(None, LOCAL_OWNER_SCOPE)
    }

    pub fn with_engine(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self::with_owner(Some(engine), owner_id)
    }

    fn with_owner(engine: Option<SurrealEngine>, owner_id: impl Into<String>) -> Self {
        let durable =
            DurableProjection::new(engine, owner_id, |owner_id: &str, entry: &JournalEntry| {
                format!("{}::{}::{}", owner_id, entry.run_id, entry.sequence_number)
            });
        Self {
            durable,
            entries: Arc::new(Mutex::new(Vec::new())),
            #[cfg(test)]
            fail_persist: false,
        }
    }

    fn row_id(&self, run_id: &str, sequence_number: u64) -> String {
        format!(
            "{}::{}::{}",
            self.durable.owner_id(),
            run_id,
            sequence_number
        )
    }

    /// One bounded keyset page of durable journal rows ordered by `record_id`.
    ///
    /// `load` drains it, so the projection is rebuilt from pages instead of one
    /// unbounded SELECT while the public `load` result stays unchanged.
    async fn load_page(
        &self,
        cursor: Option<&str>,
        limit: usize,
    ) -> std::result::Result<(Vec<JournalRow>, Option<String>), String> {
        let Some(engine) = self.durable.engine() else {
            return Ok((Vec::new(), None));
        };
        let limit = limit.clamp(1, 500);
        // One row past the page tells us whether a next page exists.
        let fetch = limit.saturating_add(1);
        let mut statement =
            String::from("SELECT * FROM persistence_journal WHERE owner_id = $owner");
        let mut bindings = vec![
            ("owner", value(self.durable.owner_id())),
            ("limit", value(fetch as i64)),
        ];
        if let Some(cursor) = cursor {
            statement.push_str(" AND record_id > $cursor");
            bindings.push(("cursor", value(cursor.to_owned())));
        }
        statement.push_str(" ORDER BY record_id ASC LIMIT $limit;");
        let mut rows: Vec<JournalRow> = engine
            .query_with(&statement, bindings)
            .await
            .map_err(|error| format!("cannot load journal: {error}"))?;
        let next = if rows.len() > limit {
            rows.truncate(limit);
            rows.last().map(|row| row.record_id.clone())
        } else {
            None
        };
        Ok((rows, next))
    }

    /// Rebuild the projection from durable rows, ordered by sequence.
    pub async fn load(&self) -> std::result::Result<usize, String> {
        if self.durable.engine().is_none() {
            return Ok(0);
        }
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let (mut page, next) = self
                .load_page(cursor.as_deref(), JOURNAL_LOAD_PAGE_SIZE)
                .await?;
            rows.append(&mut page);
            match next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        rows.sort_by_key(|row| row.sequence_number);
        let mut entries = Vec::with_capacity(rows.len());
        for row in rows {
            entries.push(
                serde_json::from_str::<JournalEntry>(&row.payload).map_err(|error| {
                    format!("cannot decode journal entry {}: {error}", row.record_id)
                })?,
            );
        }
        let count = entries.len();
        *self.entries.lock().await = entries;
        Ok(count)
    }

    fn build_entry(
        list: &[JournalEntry],
        run_id: &str,
        task_id: &str,
        transition_type: &str,
        details: Value,
    ) -> JournalEntry {
        let sequence_number = list
            .iter()
            .filter(|entry| entry.run_id == run_id)
            .map(|entry| entry.sequence_number)
            .max()
            .unwrap_or(0)
            + 1;
        JournalEntry {
            entry_id: format!("jrn_{}", uuid::Uuid::now_v7()),
            run_id: run_id.to_string(),
            task_id: task_id.to_string(),
            sequence_number,
            transition_type: transition_type.to_string(),
            details,
            timestamp: Utc::now(),
        }
    }

    async fn persist(&self, entry: &JournalEntry) -> Result<(), String> {
        #[cfg(test)]
        {
            if self.fail_persist {
                return Err("injected journal persist failure".into());
            }
        }
        let payload = serde_json::to_string(entry)
            .map_err(|error| format!("cannot encode journal entry: {error}"))?;
        let created_at: Datetime = entry
            .timestamp
            .to_rfc3339()
            .parse()
            .map_err(|error| format!("invalid journal timestamp: {error}"))?;
        let row = JournalRow {
            id: RecordId::new(
                "persistence_journal",
                self.row_id(&entry.run_id, entry.sequence_number).as_str(),
            ),
            record_id: self.row_id(&entry.run_id, entry.sequence_number),
            owner_id: self.durable.owner_id().to_string(),
            run_id: entry.run_id.clone(),
            sequence_number: i64::try_from(entry.sequence_number).unwrap_or(i64::MAX),
            payload,
            created_at,
        };
        // The caller holds the projection lock while this runs; the helper
        // only owns the engine/key derivation, so no lock is re-entered.
        self.durable
            .persist_first(entry, move |engine, key| async move {
                let mut row = row;
                row.id = RecordId::new("persistence_journal", key.as_str());
                row.record_id = key;
                let persisted: Option<JournalRow> = engine
                    .db()
                    .upsert(row.id.clone())
                    .content(row)
                    .await
                    .map_err(|error| format!("cannot persist journal entry: {error}"))?;
                drop(persisted);
                Ok(())
            })
            .await
    }

    /// Append an entry, persisting it before it enters the projection.
    ///
    /// # Errors
    ///
    /// Returns an error when the entry cannot be encoded or the durable write
    /// fails; the projection is left unchanged.
    pub async fn try_append(
        &self,
        run_id: &str,
        task_id: &str,
        transition_type: &str,
        details: Value,
    ) -> Result<JournalEntry, String> {
        let mut list = self.entries.lock().await;
        let entry = Self::build_entry(&list, run_id, task_id, transition_type, details);
        self.persist(&entry).await?;
        list.push(entry.clone());
        Ok(entry)
    }

    pub async fn append(
        &self,
        run_id: &str,
        task_id: &str,
        transition_type: &str,
        details: Value,
    ) -> JournalEntry {
        match self
            .try_append(run_id, task_id, transition_type, details.clone())
            .await
        {
            Ok(entry) => entry,
            Err(error) => {
                tracing::warn!(%error, "journal entry could not be persisted");
                // No in-memory fallback. An entry that failed to persist must
                // never enter the projection served by `read_run` or recovery.
                // Callers that must observe the failure use `try_append`; the
                // value returned here is not durable and must not be treated
                // as a committed journal entry.
                let list = self.entries.lock().await;
                Self::build_entry(&list, run_id, task_id, transition_type, details)
            }
        }
    }

    pub async fn read_run(&self, run_id: &str) -> Vec<JournalEntry> {
        let list = self.entries.lock().await;
        list.iter()
            .filter(|entry| entry.run_id == run_id)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn durable_journal_reloads_in_sequence_order() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("engine opens with the durability migration");
        let write = ExecutionJournal::with_engine(engine.clone(), "owner-a");
        write
            .try_append("run-1", "task-1", "started", serde_json::json!({"n": 1}))
            .await
            .expect("first append persists");
        write
            .try_append("run-1", "task-1", "finished", serde_json::json!({"n": 2}))
            .await
            .expect("second append persists");

        let read = ExecutionJournal::with_engine(engine, "owner-a");
        assert_eq!(read.load().await.expect("load succeeds"), 2);
        let entries = read.read_run("run-1").await;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries.first().map(|entry| entry.sequence_number), Some(1));
        assert_eq!(
            entries.get(1).map(|entry| entry.transition_type.as_str()),
            Some("finished")
        );
    }

    /// Task 10: `load` used to read every durable row in one SELECT. 120 rows at
    /// page size 50 must take exactly three bounded pages, every row once, and
    /// the full `load` must still return all of them.
    #[tokio::test]
    async fn journal_load_is_paged_and_walks_every_row_once() {
        let engine = SurrealEngine::open_isolated()
            .await
            .expect("engine opens with the durability migration");
        let write = ExecutionJournal::with_engine(engine.clone(), "owner-a");
        for n in 0..120 {
            write
                .try_append("run-page", "task-1", "step", serde_json::json!({"n": n}))
                .await
                .expect("journal entry persists");
        }

        let read = ExecutionJournal::with_engine(engine, "owner-a");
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
    async fn failed_persist_does_not_leave_a_readable_journal_entry() {
        let mut journal = ExecutionJournal::new();
        journal.fail_persist = true;

        assert!(journal
            .try_append(
                "run-failed",
                "task-1",
                "started",
                serde_json::json!({"n": 1})
            )
            .await
            .is_err());

        // `append` keeps its historical return type but must not project the
        // failed entry into the list served by `read_run`.
        let _not_durable = journal
            .append(
                "run-failed",
                "task-1",
                "retried",
                serde_json::json!({"n": 2}),
            )
            .await;
        assert!(
            journal.read_run("run-failed").await.is_empty(),
            "an unpersisted entry must not be readable"
        );

        journal.fail_persist = false;
        journal
            .try_append(
                "run-failed",
                "task-1",
                "recovered",
                serde_json::json!({"n": 3}),
            )
            .await
            .expect("persist succeeds once the failure is cleared");
        let entries = journal.read_run("run-failed").await;
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries.first().map(|entry| entry.sequence_number),
            Some(1),
            "the failed append must not consume a sequence number"
        );
    }

    #[test]
    fn journal_key_derivation_stays_owner_scoped() {
        let journal = ExecutionJournal::new();
        let mut entry = JournalEntry {
            entry_id: "jrn-1".into(),
            run_id: "run-1".into(),
            task_id: "task-1".into(),
            sequence_number: 3,
            transition_type: "started".into(),
            details: serde_json::json!({}),
            timestamp: Utc::now(),
        };
        let owner = journal.durable.owner_id();
        assert_eq!(
            journal.durable.derive_key(&entry),
            format!("{owner}::run-1::3")
        );
        entry.run_id = "run-2".into();
        assert_eq!(
            journal.durable.derive_key(&entry),
            format!("{owner}::run-2::3")
        );
    }
}
