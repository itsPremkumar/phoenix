//! Background task repository over `brain_background_task` — the durable
//! record of long-running tasks a restart must recover.

use surrealdb::types::SurrealValue;
use uuid::Uuid;
use crate::shim::db::store::{optional, value, BrainStore};
/// One durable background task row.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct BackgroundTaskRow {
    pub record_id: String,
    pub session_id: String,
    pub label: String,
    pub command: String,
    pub created_at: String,
}
/// Background task reads and writes.
pub struct BackgroundTaskRepository {
    pool: BrainStore,
}
impl BackgroundTaskRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }
    /// Durable-record a launched background task.
    pub async fn enqueue(
        &self,
        task_id: Uuid,
        session_id: Uuid,
        label: &str,
        command: &str,
    ) -> Result<(), String> {
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_background_task', $record_id) SET \
                 record_id: $record_id, session_id: $session_id, label: $label, \
                 command: $command, created_at: $now;",
            )
            .bind(("record_id", value(task_id.to_string())))
            .bind(("session_id", value(session_id.to_string())))
            .bind(("label", value(label.to_string())))
            .bind(("command", value(command.to_string())))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("background task enqueue failed: {e}"))?
            .check()
            .map_err(|e| format!("background task enqueue failed: {e}"))?;
        Ok(())
    }
    /// Every recorded task, oldest first.
    pub async fn all(&self) -> Result<Vec<BackgroundTaskRow>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT record_id, session_id, label, command, created_at \
                 FROM brain_background_task ORDER BY created_at ASC;",
            )
            .await
            .map_err(|e| format!("background task query failed: {e}"))?
            .check()
            .map_err(|e| format!("background task query failed: {e}"))?;
        let rows: Vec<BackgroundTaskRow> = response
            .take(0)
            .map_err(|e| format!("background task decode failed: {e}"))?;
        Ok(rows)
    }
    /// Remove one task's record (delivered or finished).
    pub async fn clear(&self, task_id: &Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_background_task WHERE record_id = $id;")
            .bind(("id", value(task_id.to_string())))
            .await
            .map_err(|e| format!("background task clear failed: {e}"))?
            .check()
            .map_err(|e| format!("background task clear failed: {e}"))?;
        Ok(())
    }
}
fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
