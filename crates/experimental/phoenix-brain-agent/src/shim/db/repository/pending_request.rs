//! Pending request repository over `brain_pending_request` — the durable
//! record of requests parked waiting on a long-running action.

use surrealdb::types::SurrealValue;

use uuid::Uuid;

use crate::shim::db::store::{optional, value, BrainStore};

/// One pending-request row.
#[derive(Debug, Clone, surrealdb::types::SurrealValue)]
pub struct PendingRequestRow {
    pub record_id: String,
    pub session_id: String,
    pub message: String,
    pub channel: Option<String>,
    pub created_at: String,
}

/// Pending request reads and writes.
pub struct PendingRequestRepository {
    pool: BrainStore,
}

impl PendingRequestRepository {
    pub fn new(pool: BrainStore) -> Self {
        Self { pool }
    }

    /// Record a parked request.
    pub async fn insert(
        &self,
        request_id: Uuid,
        session_id: Uuid,
        message: &str,
        channel: Option<&str>,
        tool_context: Option<&str>,
    ) -> Result<(), String> {
        let _ = tool_context;
        self.pool
            .db()
            .query(
                "UPSERT type::record('brain_pending_request', $record_id) SET \
                 record_id: $record_id, session_id: $session_id, message: $message, \
                 channel: $channel, created_at: $now;",
            )
            .bind(("record_id", value(request_id.to_string())))
            .bind(("session_id", value(session_id.to_string())))
            .bind(("message", value(message.to_string())))
            .bind(("channel", optional(channel.map(str::to_string))))
            .bind(("now", value(now())))
            .await
            .map_err(|e| format!("pending request insert failed: {e}"))?
            .check()
            .map_err(|e| format!("pending request insert failed: {e}"))?;
        Ok(())
    }

    /// One pending request by id, if present.
    pub async fn get(&self, id: Uuid) -> Result<Option<PendingRequestRow>, String> {
        let mut response = self
            .pool
            .db()
            .query(
                "SELECT record_id, session_id, message, channel, created_at \
                 FROM brain_pending_request WHERE record_id = $id LIMIT 1;",
            )
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("pending request query failed: {e}"))?
            .check()
            .map_err(|e| format!("pending request query failed: {e}"))?;
        let rows: Vec<PendingRequestRow> = response
            .take(0)
            .map_err(|e| format!("pending request decode failed: {e}"))?;
        Ok(rows.into_iter().next())
    }

    /// Remove one delivered request.
    pub async fn delete(&self, id: Uuid) -> Result<(), String> {
        self.pool
            .db()
            .query("DELETE FROM brain_pending_request WHERE record_id = $id;")
            .bind(("id", value(id.to_string())))
            .await
            .map_err(|e| format!("pending request delete failed: {e}"))?
            .check()
            .map_err(|e| format!("pending request delete failed: {e}"))?;
        Ok(())
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}
