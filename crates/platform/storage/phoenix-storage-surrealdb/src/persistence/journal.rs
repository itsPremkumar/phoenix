//! Write-Ahead Execution Journal.
//!
//! Records all workflow state transitions, tool invocations, and external mutations
//! to an append-only journal before they are committed, ensuring deterministic auditing.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntry {
    pub entry_id: String,
    pub run_id: String,
    pub task_id: String,
    pub sequence_number: u64,
    pub transition_type: String, // 'state_changed' | 'tool_called' | 'checkpoint_saved' | 'side_effect_committed'
    pub details: Value,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct ExecutionJournal {
    entries: Arc<Mutex<Vec<JournalEntry>>>,
}

impl Default for ExecutionJournal {
    fn default() -> Self {
        Self::new()
    }
}

impl ExecutionJournal {
    pub fn new() -> Self {
        Self {
            entries: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Appends a new event to the write-ahead journal.
    pub async fn append(
        &self,
        run_id: &str,
        task_id: &str,
        transition_type: &str,
        details: Value,
    ) -> JournalEntry {
        let mut list = self.entries.lock().await;
        let sequence_number = list.len() as u64 + 1;
        let entry = JournalEntry {
            entry_id: format!("jrn_{}", uuid::Uuid::now_v7()),
            run_id: run_id.to_string(),
            task_id: task_id.to_string(),
            sequence_number,
            transition_type: transition_type.to_string(),
            details,
            timestamp: Utc::now(),
        };
        list.push(entry.clone());
        entry
    }

    /// Reads back all journal entries for a run in strict chronological order.
    pub async fn read_run(&self, run_id: &str) -> Vec<JournalEntry> {
        let list = self.entries.lock().await;
        list.iter()
            .filter(|e| e.run_id == run_id)
            .cloned()
            .collect()
    }
}
