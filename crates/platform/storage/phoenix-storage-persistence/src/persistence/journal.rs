use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Mutex;

use phoenix_surreal_engine::{value, SurrealEngine, LOCAL_OWNER_SCOPE};
use surrealdb::types::{Datetime, RecordId, SurrealValue};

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
#[derive(Clone)]
pub struct ExecutionJournal {
    engine: Option<SurrealEngine>,
    owner_id: String,
    entries: Arc<Mutex<Vec<JournalEntry>>>,
}

impl Default for ExecutionJournal {
    fn default() -> Self {
        Self::new()
    }
}

impl ExecutionJournal {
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
            entries: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn row_id(&self, run_id: &str, sequence_number: u64) -> String {
        format!("{}::{}::{sequence_number}", self.owner_id, run_id)
    }

    /// Rebuild the projection from durable rows, ordered by sequence.
    pub async fn load(&self) -> std::result::Result<usize, String> {
        let Some(engine) = &self.engine else {
            return Ok(0);
        };
        let mut rows: Vec<JournalRow> = engine
            .query_with(
                "SELECT * FROM persistence_journal WHERE owner_id = $owner ORDER BY sequence_number ASC;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(|error| format!("cannot load journal: {error}"))?;
        rows.sort_by_key(|row| row.sequence_number);
        let mut entries = Vec::with_capacity(rows.len());
        for row in rows {
            entries.push(
                serde_json::from_str::<JournalEntry>(&row.payload)
                    .map_err(|error| format!("cannot decode journal entry {}: {error}", row.record_id))?,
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

    async fn persist(&self, entry: &JournalEntry) -> std::result::Result<(), String> {
        let Some(engine) = &self.engine else {
            return Ok(());
        };
        let key = self.row_id(&entry.run_id, entry.sequence_number);
        let payload = serde_json::to_string(entry)
            .map_err(|error| format!("cannot encode journal entry: {error}"))?;
        let created_at: Datetime = entry
            .timestamp
            .to_rfc3339()
            .parse()
            .map_err(|error| format!("invalid journal timestamp: {error}"))?;
        let row = JournalRow {
            id: RecordId::new("persistence_journal", key.as_str()),
            record_id: key,
            owner_id: self.owner_id.clone(),
            run_id: entry.run_id.clone(),
            sequence_number: entry.sequence_number as i64,
            payload,
            created_at,
        };
        let _: Option<JournalRow> = engine
            .db()
            .upsert(row.id.clone())
            .content(row)
            .await
            .map_err(|error| format!("cannot persist journal entry: {error}"))?;
        Ok(())
    }

    pub async fn try_append(
        &self,
        run_id: &str,
        task_id: &str,
        transition_type: &str,
        details: Value,
    ) -> std::result::Result<JournalEntry, String> {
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
                let mut list = self.entries.lock().await;
                let entry = Self::build_entry(&list, run_id, task_id, transition_type, details);
                list.push(entry.clone());
                entry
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
        let engine = SurrealEngine::open_in_memory()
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
        assert_eq!(entries[0].sequence_number, 1);
        assert_eq!(entries[1].transition_type, "finished");
    }
}
