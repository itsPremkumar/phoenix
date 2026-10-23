//! Cursor-addressable reads for the SurrealDB audit stream.

use async_trait::async_trait;
use phoenix_core::{AuditEvent, AuditKind, PhoenixError, Result};
use phoenix_storage::{AuditReadRepository, AuditRow};
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, SurrealValue, Value};

use crate::{SurrealCoreStore, engine::value};

#[derive(Debug, SurrealValue)]
struct AuditRecord {
    record_id: String,
    seq: i64,
    created_at: Datetime,
    kind: String,
    outcome: String,
    action: String,
    actor: String,
    actor_id: String,
    agent_id: Option<String>,
    session_id: Option<String>,
    run_id: Option<String>,
    tool_name: Option<String>,
    tool_call_id: Option<String>,
    summary: String,
    source_id: String,
    source_sequence: i64,
}

#[derive(Debug, SurrealValue)]
struct ExistingAuditIdentity {
    owner_id: String,
    seq: i64,
}

#[derive(Debug, SurrealValue)]
struct AuditCursor {
    seq: i64,
}

#[derive(Debug, Serialize, Deserialize, SurrealValue)]
struct NewAuditRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    outcome: String,
    subject: String,
    detail: Option<Value>,
    created_at: Datetime,
    seq: i64,
    kind: String,
    action: String,
    actor: String,
    actor_id: String,
    agent_id: Option<String>,
    session_id: Option<String>,
    run_id: Option<String>,
    tool_name: Option<String>,
    tool_call_id: Option<String>,
    summary: String,
    source_id: String,
    source_sequence: i64,
}

#[derive(Clone)]
pub struct SurrealAuditRepository {
    core: SurrealCoreStore,
}

impl SurrealAuditRepository {
    pub fn new(core: SurrealCoreStore) -> Self {
        Self { core }
    }

    fn row(record: AuditRecord) -> AuditRow {
        AuditRow {
            seq: record.seq,
            id: record.record_id,
            at: record.created_at.to_string(),
            kind: record.kind,
            outcome: record.outcome,
            action: record.action,
            actor: record.actor,
            actor_id: record.actor_id,
            agent_id: record.agent_id,
            session_id: record.session_id,
            run_id: record.run_id,
            tool_name: record.tool_name,
            tool_call_id: record.tool_call_id,
            summary: record.summary,
            source_id: record.source_id,
            source_sequence: record.source_sequence,
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
}

#[async_trait]
impl AuditReadRepository for SurrealAuditRepository {
    async fn append(&self, owner_id: &str, event: &AuditEvent) -> Result<i64> {
        let owner_id = owner_id.to_string();
        let event = event.clone();
        let core = self.core.clone();
        let event_id = RecordId::new("audit_event", event.id.as_str());
        let cursor_id = RecordId::new("audit_cursor", "global");
        core.engine()
            .transaction(move |transaction| {
                Box::pin(async move {
                    let mut response = transaction
                        .query("SELECT owner_id, seq FROM audit_event WHERE source_id = $source AND source_sequence = $source_sequence LIMIT 1;")
                        .bind(("source", value(event.source_id.clone())))
                        .bind(("source_sequence", value(event.source_sequence)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(format!("cannot check audit replay: {error}")))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(format!("cannot check audit replay: {error}")))?;
                    let replay: Vec<ExistingAuditIdentity> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(format!("cannot decode audit replay: {error}")))?;
                    if let Some(existing) = replay.first() {
                        if existing.owner_id != owner_id {
                            return Err(crate::SurrealError::Record(
                                "audit replay key is already owned by another principal".into(),
                            ));
                        }
                        return Ok(existing.seq);
                    }

                    let mut response = transaction
                        .query("SELECT record_id FROM $id LIMIT 1;")
                        .bind(("id", value(event_id.clone())))
                        .await
                        .map_err(|error| crate::SurrealError::Query(format!("cannot check audit identity: {error}")))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(format!("cannot check audit identity: {error}")))?;
                    let existing_id: Vec<AuditIdentity> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(format!("cannot decode audit identity: {error}")))?;
                    if !existing_id.is_empty() {
                        return Err(crate::SurrealError::Record(
                            "audit event id is already in use".into(),
                        ));
                    }

                    let mut response = transaction
                        .query("UPSERT $cursor SET key = 'global', seq = IF seq = NONE THEN 1 ELSE seq + 1 END RETURN AFTER;")
                        .bind(("cursor", value(cursor_id)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(format!("cannot allocate audit cursor: {error}")))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(format!("cannot allocate audit cursor: {error}")))?;
                    let cursors: Vec<AuditCursor> = response
                        .take(0)
                        .map_err(|error| crate::SurrealError::Query(format!("cannot decode audit cursor: {error}")))?;
                    let seq = cursors
                        .first()
                        .map(|cursor| cursor.seq)
                        .ok_or_else(|| crate::SurrealError::Record("audit cursor allocation returned no record".into()))?;

                    let created_at = event
                        .at
                        .parse::<Datetime>()
                        .map_err(|error| crate::SurrealError::Record(format!("invalid audit timestamp: {error}")))?;
                    let record = NewAuditRecord {
                        id: event_id.clone(),
                        record_id: event.id,
                        owner_id,
                        outcome: event.outcome.as_str().to_string(),
                        subject: event.action.clone(),
                        detail: None,
                        created_at,
                        seq,
                        kind: event.kind.as_str().to_string(),
                        action: event.action,
                        actor: event.actor.as_str().to_string(),
                        actor_id: event.actor_id,
                        agent_id: event.agent_id,
                        session_id: event.session_id,
                        run_id: event.run_id,
                        tool_name: event.tool_name,
                        tool_call_id: event.tool_call_id,
                        summary: event.summary,
                        source_id: event.source_id,
                        source_sequence: event.source_sequence,
                    };
                    transaction
                        .query("CREATE $id CONTENT $event;")
                        .bind(("id", value(event_id)))
                        .bind(("event", value(record)))
                        .await
                        .map_err(|error| crate::SurrealError::Query(format!("cannot create audit event: {error}")))?
                        .check()
                        .map_err(|error| crate::SurrealError::Query(format!("cannot create audit event: {error}")))?;
                    Ok(seq)
                })
            })
            .await
            .map_err(Self::storage_error)
    }

    async fn list_after(
        &self,
        after: i64,
        limit: usize,
        kind: Option<AuditKind>,
    ) -> Result<Vec<AuditRow>> {
        let kind = kind.map(|kind| kind.as_str().to_string());
        let records: Vec<AuditRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM audit_event WHERE seq > $after AND ($kind = NONE OR kind = $kind) ORDER BY seq ASC LIMIT $limit;",
                vec![
                    ("after", value(after)),
                    ("kind", crate::engine::optional(kind)),
                    ("limit", value(limit.clamp(1, 1000) as i64)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(records.into_iter().map(Self::row).collect())
    }

    async fn list_recent(&self, limit: usize) -> Result<Vec<AuditRow>> {
        let records: Vec<AuditRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM audit_event ORDER BY seq DESC LIMIT $limit;",
                vec![("limit", value(limit.clamp(1, 1000) as i64))],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(records.into_iter().map(Self::row).collect())
    }

    async fn latest_cursor(&self) -> Result<i64> {
        #[derive(SurrealValue)]
        struct Cursor {
            seq: i64,
        }
        let records: Vec<Cursor> = self
            .core
            .engine()
            .query("SELECT seq FROM audit_event ORDER BY seq DESC LIMIT 1;")
            .await
            .map_err(Self::storage_error)?;
        Ok(records.first().map_or(0, |record| record.seq))
    }

    async fn get(&self, id: &str) -> Result<Option<AuditRow>> {
        let records: Vec<AuditRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM $id LIMIT 1;",
                vec![("id", value(RecordId::new("audit_event", id)))],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(records.into_iter().next().map(Self::row))
    }
}

#[derive(Debug, SurrealValue)]
struct AuditIdentity {
    record_id: String,
}
