//! The audit stream: a durable, cursor-addressable record of what Phoenix did.
//!
//! The stream is append-only and metadata-only. It answers "what happened, and how did it
//! end" without holding a prompt, a tool argument or a model reply.

use std::sync::Arc;

use phoenix_core::{AuditActor, AuditEvent, AuditKind, AuditOutcome, PhoenixError, Result};
use rusqlite::{params, OptionalExtension, Row};

/// One stored audit event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRow {
    /// The cursor position of the event. It only ever increases.
    pub seq: i64,
    /// The stable identifier of the event.
    pub id: String,
    pub at: String,
    pub kind: String,
    pub outcome: String,
    pub action: String,
    pub actor: String,
    pub actor_id: String,
    pub agent_id: Option<String>,
    pub session_id: Option<String>,
    pub run_id: Option<String>,
    pub tool_name: Option<String>,
    pub tool_call_id: Option<String>,
    pub summary: String,
    pub source_id: String,
    pub source_sequence: i64,
}

const AUDIT_COLUMNS: &str = "seq, id, at, kind, outcome, action, actor, actor_id, agent_id, session_id, run_id, tool_name, tool_call_id, summary, source_id, source_sequence";

fn audit_row(row: &Row<'_>) -> rusqlite::Result<AuditRow> {
    Ok(AuditRow {
        seq: row.get(0)?,
        id: row.get(1)?,
        at: row.get(2)?,
        kind: row.get(3)?,
        outcome: row.get(4)?,
        action: row.get(5)?,
        actor: row.get(6)?,
        actor_id: row.get(7)?,
        agent_id: row.get(8)?,
        session_id: row.get(9)?,
        run_id: row.get(10)?,
        tool_name: row.get(11)?,
        tool_call_id: row.get(12)?,
        summary: row.get(13)?,
        source_id: row.get(14)?,
        source_sequence: row.get(15)?,
    })
}

impl crate::Store {
    /// Append one audit event.
    ///
    /// The append is idempotent on `(source_id, source_sequence)`: recording the same event
    /// twice stores it once and returns the stored cursor. That is what makes a replay safe.
    pub async fn append_audit_event(&self, event: &AuditEvent) -> Result<i64> {
        let pool = self.pool.clone();
        let event = event.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT OR IGNORE INTO audit_events(id, at, kind, outcome, action, actor, actor_id, agent_id, session_id, run_id, tool_name, tool_call_id, summary, source_id, source_sequence) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                        params![
                            event.id,
                            event.at,
                            event.kind.as_str(),
                            event.outcome.as_str(),
                            event.action,
                            event.actor.as_str(),
                            event.actor_id,
                            event.agent_id,
                            event.session_id,
                            event.run_id,
                            event.tool_name,
                            event.tool_call_id,
                            event.summary,
                            event.source_id,
                            event.source_sequence,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT seq FROM audit_events WHERE source_id = ?1 AND source_sequence = ?2",
                        params![event.source_id, event.source_sequence],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The events after a cursor, oldest first.
    pub async fn list_audit_events(
        &self,
        after: i64,
        limit: usize,
        kind: Option<AuditKind>,
    ) -> Result<Vec<AuditRow>> {
        let pool = self.pool.clone();
        let kind = kind.map(|kind| kind.as_str().to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {AUDIT_COLUMNS} FROM audit_events WHERE seq > ?1 AND (?2 IS NULL OR kind = ?2) ORDER BY seq ASC LIMIT ?3"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        params![after, kind, limit.clamp(1, 1000) as i64],
                        audit_row,
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The newest events, newest first.
    pub async fn list_recent_audit_events(&self, limit: usize) -> Result<Vec<AuditRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {AUDIT_COLUMNS} FROM audit_events ORDER BY seq DESC LIMIT ?1"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit.clamp(1, 1000) as i64], audit_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The cursor of the newest event, or zero when the stream is empty.
    pub async fn latest_audit_cursor(&self) -> Result<i64> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        "SELECT COALESCE(MAX(seq), 0) FROM audit_events",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// One audit event by its identifier.
    pub async fn get_audit_event(&self, id: &str) -> Result<Option<AuditRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .query_row(
                        &format!("SELECT {AUDIT_COLUMNS} FROM audit_events WHERE id = ?1"),
                        params![id],
                        audit_row,
                    )
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

impl AuditRow {
    /// Turn the stored row back into the domain event.
    pub fn to_event(&self) -> AuditEvent {
        AuditEvent {
            id: self.id.clone(),
            at: self.at.clone(),
            kind: AuditKind::parse(&self.kind).unwrap_or(AuditKind::AgentRun),
            outcome: AuditOutcome::parse(&self.outcome).unwrap_or(AuditOutcome::Unknown),
            action: self.action.clone(),
            actor: AuditActor::parse(&self.actor).unwrap_or(AuditActor::System),
            actor_id: self.actor_id.clone(),
            agent_id: self.agent_id.clone(),
            session_id: self.session_id.clone(),
            run_id: self.run_id.clone(),
            tool_name: self.tool_name.clone(),
            tool_call_id: self.tool_call_id.clone(),
            summary: self.summary.clone(),
            source_id: self.source_id.clone(),
            source_sequence: self.source_sequence,
        }
    }
}

/// Convenience constructor mirroring the other storage helpers.
pub fn audit_service(store: Arc<crate::Store>) -> Arc<crate::Store> {
    store
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn event(source: &str, sequence: i64) -> AuditEvent {
        AuditEvent::new(
            AuditKind::AgentRun,
            AuditOutcome::Succeeded,
            "agent.run.finished",
            source,
            sequence,
        )
        .with_run("run_1")
        .with_summary("the run finished")
    }

    #[tokio::test]
    async fn events_are_appended_and_read_back_in_order() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("audit.db")).unwrap();
        store.append_audit_event(&event("run_1", 1)).await.unwrap();
        store.append_audit_event(&event("run_1", 2)).await.unwrap();
        let events = store.list_audit_events(0, 10, None).await.unwrap();
        assert_eq!(events.len(), 2);
        assert!(events[0].seq < events[1].seq);
        assert_eq!(events[0].kind, "agent_run");
        assert_eq!(events[0].outcome, "succeeded");
    }

    #[tokio::test]
    async fn the_cursor_reads_only_what_is_new() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("audit.db")).unwrap();
        store.append_audit_event(&event("run_1", 1)).await.unwrap();
        let first = store.list_audit_events(0, 10, None).await.unwrap();
        let cursor = first[0].seq;
        store.append_audit_event(&event("run_1", 2)).await.unwrap();
        let after = store.list_audit_events(cursor, 10, None).await.unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].source_sequence, 2);
    }

    #[tokio::test]
    async fn a_replayed_event_is_stored_once() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("audit.db")).unwrap();
        let first = store.append_audit_event(&event("run_1", 1)).await.unwrap();
        let second = store.append_audit_event(&event("run_1", 1)).await.unwrap();
        assert_eq!(first, second);
        assert_eq!(store.list_audit_events(0, 10, None).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_latest_cursor_is_zero_on_an_empty_stream() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("audit.db")).unwrap();
        assert_eq!(store.latest_audit_cursor().await.unwrap(), 0);
        store.append_audit_event(&event("run_1", 1)).await.unwrap();
        assert!(store.latest_audit_cursor().await.unwrap() > 0);
    }

    #[tokio::test]
    async fn the_stream_can_be_filtered_by_kind() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("audit.db")).unwrap();
        store.append_audit_event(&event("run_1", 1)).await.unwrap();
        let mut tool = AuditEvent::new(
            AuditKind::ToolAction,
            AuditOutcome::Failed,
            "tool.action.finished",
            "run_1",
            2,
        );
        tool.tool_name = Some("fs_read".into());
        store.append_audit_event(&tool).await.unwrap();
        let tools = store
            .list_audit_events(0, 10, Some(AuditKind::ToolAction))
            .await
            .unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].tool_name.as_deref(), Some("fs_read"));
    }
}
