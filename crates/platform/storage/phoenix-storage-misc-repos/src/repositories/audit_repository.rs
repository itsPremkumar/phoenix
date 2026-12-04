use crate::{AuditReadRepository, AuditRow};
use async_trait::async_trait;
use phoenix_core::{AuditEvent, AuditKind, PhoenixError, Result};
use phoenix_security::{redact_json, Redactor};
use serde::{Deserialize, Serialize};
use surrealdb::types::{Datetime, RecordId, SurrealValue, Value};

use crate::{engine::value, SurrealCoreStore};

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
    detail: Option<Value>,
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

    /// Detail is caller-controlled: it may contain credentials or a large
    /// payload. Reads expose only a bounded, canonically redacted JSON string;
    /// the durable row still keeps the full detail for audit fidelity.
    const MAX_EXPOSED_DETAIL_CHARS: usize = 512;

    fn redacted_detail(detail: Option<Value>) -> Option<String> {
        let redactor = Redactor::new();
        let text = redact_json(&detail?.into_json_value(), &redactor).to_string();
        if text.chars().count() <= Self::MAX_EXPOSED_DETAIL_CHARS {
            return Some(text);
        }
        let mut prefix: String = text.chars().take(Self::MAX_EXPOSED_DETAIL_CHARS).collect();
        prefix.push_str("…[truncated]");
        Some(prefix)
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
            detail: Self::redacted_detail(record.detail),
        }
    }

    fn storage_error(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    /// Canonical append path. The legacy `append_audit` endpoint carried an
    /// optional structured `detail`; this is where it is preserved instead of
    /// being dropped. The caller's timestamp is taken from `event.at`, and the
    /// owner-scoped replay key and global cursor are unchanged.
    pub async fn append_with_detail(
        &self,
        owner_id: &str,
        event: &AuditEvent,
        detail: Option<Value>,
    ) -> Result<i64> {
        let owner_id = owner_id.to_string();
        let event = event.clone();
        let core = self.core.clone();
        let event_id = RecordId::new("audit_event", event.id.as_str());
        let cursor_id = RecordId::new("audit_cursor", "global");
        // Durable replay key for the per-source sequence counter. Scoping the
        // counter by owner prevents one tenant's events from consuming another
        // tenant's sequence numbers.
        let source_key = format!("{owner_id}::{}", event.source_id);
        let source_cursor_id = RecordId::new("audit_source_cursor", source_key.as_str());
        core.engine()
            .transaction(move |transaction| {
                Box::pin(async move {
                    if event.source_sequence != 0 {
                        let mut response = transaction
                            .query("SELECT owner_id, seq FROM audit_event WHERE owner_id = $owner AND source_id = $source AND source_sequence = $source_sequence LIMIT 1;")
                            .bind(("owner", value(owner_id.clone())))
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

                    // S-06: a zero source_sequence is a request to allocate
                    // from a durable counter, in the SAME transaction as the
                    // row. A process-local atomic would replay keys after a
                    // restart and the UNIQUE index would silently drop them.
                    let source_sequence = if event.source_sequence == 0 {
                        let mut response = transaction
                            .query("UPSERT $id SET key = $key, seq = IF seq = NONE THEN 1 ELSE seq + 1 END RETURN AFTER;")
                            .bind(("id", value(source_cursor_id)))
                            .bind(("key", value(source_key)))
                            .await
                            .map_err(|error| crate::SurrealError::Query(format!("cannot allocate audit source sequence: {error}")))?
                            .check()
                            .map_err(|error| crate::SurrealError::Query(format!("cannot allocate audit source sequence: {error}")))?;
                        let cursors: Vec<AuditCursor> = response.take(0).map_err(|error| {
                            crate::SurrealError::Query(format!(
                                "cannot decode audit source sequence: {error}"
                            ))
                        })?;
                        cursors.first().map(|cursor| cursor.seq).ok_or_else(|| {
                            crate::SurrealError::Record(
                                "audit source sequence allocation returned no record".into(),
                            )
                        })?
                    } else {
                        event.source_sequence
                    };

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
                        detail,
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
                        source_sequence,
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
}

#[async_trait]
impl AuditReadRepository for SurrealAuditRepository {
    async fn append(&self, owner_id: &str, event: &AuditEvent) -> Result<i64> {
        // `AuditEvent` now carries the optional structured detail, so the
        // canonical trait path forwards it instead of hardcoding `None`.
        // `append_with_detail` remains available for callers that pass the
        // payload separately (e.g. the legacy endpoint). The caller timestamp
        // remains `event.at`.
        let detail = event.detail.clone().map(value);
        self.append_with_detail(owner_id, event, detail).await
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

    async fn list_after_for_owner(
        &self,
        owner_id: &str,
        after: i64,
        limit: usize,
        kind: Option<AuditKind>,
    ) -> Result<Vec<AuditRow>> {
        let kind = kind.map(|kind| kind.as_str().to_string());
        let records: Vec<AuditRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM audit_event WHERE owner_id = $owner AND seq > $after AND ($kind = NONE OR kind = $kind) ORDER BY seq ASC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("after", value(after)),
                    ("kind", crate::engine::optional(kind)),
                    ("limit", value(limit.clamp(1, 1000) as i64)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(records.into_iter().map(Self::row).collect())
    }

    async fn list_recent_for_owner(&self, owner_id: &str, limit: usize) -> Result<Vec<AuditRow>> {
        let records: Vec<AuditRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM audit_event WHERE owner_id = $owner ORDER BY seq DESC LIMIT $limit;",
                vec![
                    ("owner", value(owner_id.to_string())),
                    ("limit", value(limit.clamp(1, 1000) as i64)),
                ],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(records.into_iter().map(Self::row).collect())
    }

    async fn latest_cursor_for_owner(&self, owner_id: &str) -> Result<i64> {
        #[derive(SurrealValue)]
        struct Cursor {
            seq: i64,
        }
        let records: Vec<Cursor> = self
            .core
            .engine()
            .query_with(
                "SELECT seq FROM audit_event WHERE owner_id = $owner ORDER BY seq DESC LIMIT 1;",
                vec![("owner", value(owner_id.to_string()))],
            )
            .await
            .map_err(Self::storage_error)?;
        Ok(records.first().map_or(0, |record| record.seq))
    }

    async fn get_for_owner(&self, owner_id: &str, id: &str) -> Result<Option<AuditRow>> {
        let records: Vec<AuditRecord> = self
            .core
            .engine()
            .query_with(
                "SELECT * FROM $id WHERE owner_id = $owner LIMIT 1;",
                vec![
                    ("id", value(RecordId::new("audit_event", id))),
                    ("owner", value(owner_id.to_string())),
                ],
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

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{AuditKind, AuditOutcome};
    use phoenix_surreal_engine::SurrealEngine;

    #[tokio::test]
    async fn owner_scoped_reads_and_durable_source_sequences() {
        let engine = SurrealEngine::open_in_memory()
            .await
            .expect("engine opens with migration 0024");
        let repo = SurrealAuditRepository::new(SurrealCoreStore::new(engine));
        for owner in ["owner-a", "owner-b"] {
            let event = AuditEvent::new(
                AuditKind::AgentRun,
                AuditOutcome::Started,
                "test.event",
                "shared-source",
                0,
            );
            let seq = repo.append(owner, &event).await.expect("append succeeds");
            assert!(seq > 0);
        }
        assert_eq!(
            repo.list_recent_for_owner("owner-a", 10)
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            repo.list_recent_for_owner("owner-b", 10)
                .await
                .unwrap()
                .len(),
            1
        );

        let rows = repo.list_recent_for_owner("owner-a", 10).await.unwrap();
        assert_eq!(rows[0].source_sequence, 1);
        let rows = repo.list_recent_for_owner("owner-b", 10).await.unwrap();
        assert_eq!(rows[0].source_sequence, 1);
    }

    #[tokio::test]
    async fn two_owners_replay_the_same_source_key_without_sharing_sequences() {
        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let repo = SurrealAuditRepository::new(SurrealCoreStore::new(engine.clone()));
        let event_a = AuditEvent::new(
            AuditKind::AgentRun,
            AuditOutcome::Started,
            "replay.event",
            "shared-source",
            7,
        );
        let mut event_b = event_a.clone();
        event_b.id = format!("aud_{}", uuid::Uuid::new_v4().simple());
        event_b.summary = "owner-b copy".into();

        let seq_a = repo
            .append("owner-a", &event_a)
            .await
            .expect("owner-a append");
        let seq_b = repo
            .append("owner-b", &event_b)
            .await
            .expect("owner-b append is not an owner-a replay");
        assert_ne!(seq_a, seq_b, "the global cursor stays monotonic");
        assert!(seq_b > seq_a);

        let mut replay = event_a.clone();
        replay.summary = "changed on replay".into();
        let replayed = repo
            .append("owner-a", &replay)
            .await
            .expect("owner-a replay is idempotent");
        assert_eq!(replayed, seq_a, "a replay returns its original sequence");

        let rows_a = repo.list_recent_for_owner("owner-a", 10).await.unwrap();
        let rows_b = repo.list_recent_for_owner("owner-b", 10).await.unwrap();
        assert_eq!(rows_a.len(), 1, "replay did not create a second row");
        assert_eq!(rows_b.len(), 1);
        assert_eq!(rows_a[0].source_sequence, 7);
        assert_eq!(rows_b[0].source_sequence, 7);
        assert_eq!(rows_b[0].summary, "owner-b copy");
        assert_eq!(repo.latest_cursor().await.unwrap(), seq_b);
        assert_eq!(
            repo.latest_cursor_for_owner("owner-a").await.unwrap(),
            seq_a
        );
        assert_eq!(
            repo.latest_cursor_for_owner("owner-b").await.unwrap(),
            seq_b
        );
    }

    #[tokio::test]
    async fn canonical_append_preserves_detail_and_the_caller_timestamp() {
        #[derive(Debug, SurrealValue)]
        struct StoredAuditRow {
            detail: Option<Value>,
            created_at: Datetime,
        }

        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let repo = SurrealAuditRepository::new(SurrealCoreStore::new(engine.clone()));
        let mut event = AuditEvent::new(
            AuditKind::ToolAction,
            AuditOutcome::Succeeded,
            "tool.called",
            "detail-source",
            1,
        );
        event.at = "2026-01-02T03:04:05Z".into();
        let expected_at = event
            .at
            .parse::<Datetime>()
            .expect("valid caller timestamp");
        let detail = value(serde_json::json!({"tool": "search", "hits": 3}));
        repo.append_with_detail("owner-a", &event, Some(detail.clone()))
            .await
            .expect("detail-bearing append succeeds");

        let rows: Vec<StoredAuditRow> = engine
            .query_with(
                "SELECT detail, created_at FROM $id;",
                vec![("id", value(RecordId::new("audit_event", event.id.as_str())))],
            )
            .await
            .expect("stored row is readable");
        let stored = rows.first().expect("audit row exists");
        assert_eq!(stored.detail, Some(detail));
        assert_eq!(stored.created_at.to_string(), expected_at.to_string());
    }

    #[tokio::test]
    async fn append_carries_event_detail_into_the_stored_row() {
        #[derive(Debug, SurrealValue)]
        struct StoredDetail {
            detail: Option<Value>,
        }

        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let repo = SurrealAuditRepository::new(SurrealCoreStore::new(engine.clone()));
        let detail = serde_json::json!({"tool": "search", "hits": 3});
        let event = AuditEvent::new(
            AuditKind::ToolAction,
            AuditOutcome::Succeeded,
            "tool.called",
            "detail-source",
            1,
        )
        .with_detail(detail.clone());

        repo.append("owner-a", &event)
            .await
            .expect("detailed append succeeds");

        let stored: Vec<StoredDetail> = engine
            .query_with(
                "SELECT detail FROM $id;",
                vec![("id", value(RecordId::new("audit_event", event.id.as_str())))],
            )
            .await
            .expect("stored row is readable");
        assert_eq!(
            stored.first().expect("audit row exists").detail,
            Some(value(detail)),
            "the trait append persists the event detail"
        );
    }

    #[tokio::test]
    async fn append_without_detail_stores_none() {
        #[derive(Debug, SurrealValue)]
        struct StoredDetail {
            detail: Option<Value>,
        }

        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let repo = SurrealAuditRepository::new(SurrealCoreStore::new(engine.clone()));
        let event = AuditEvent::new(
            AuditKind::AgentRun,
            AuditOutcome::Started,
            "run.started",
            "no-detail-source",
            1,
        );
        assert_eq!(event.detail, None, "new() leaves detail unset");

        repo.append("owner-b", &event)
            .await
            .expect("plain append succeeds");

        let stored: Vec<StoredDetail> = engine
            .query_with(
                "SELECT detail FROM $id;",
                vec![("id", value(RecordId::new("audit_event", event.id.as_str())))],
            )
            .await
            .expect("stored row is readable");
        assert_eq!(
            stored.first().expect("audit row exists").detail,
            None,
            "no detail is written when the event carries none"
        );
    }

    /// Pure-logic coverage of the read path: every read method funnels its
    /// stored row through `row()`, so this proves detail is exposed without
    /// needing a datastore (no embedded engine).
    #[test]
    fn read_path_exposes_stored_detail_bounded_and_redacted() {
        let fake_key = "sk-abcdefghijklmnopqrstuvwxyz123456";
        let stored = AuditRecord {
            record_id: "aud_detail_read".into(),
            seq: 1,
            created_at: "2026-01-02T03:04:05Z"
                .parse::<Datetime>()
                .expect("valid timestamp"),
            kind: "tool_action".into(),
            outcome: "succeeded".into(),
            action: "tool.called".into(),
            actor: "system".into(),
            actor_id: "phoenix".into(),
            agent_id: None,
            session_id: None,
            run_id: None,
            tool_name: Some("search".into()),
            tool_call_id: None,
            summary: "tool finished".into(),
            source_id: "test".into(),
            source_sequence: 1,
            detail: Some(value(serde_json::json!({
                "tool": "search",
                "hits": 3,
                "api_key": fake_key,
            }))),
        };

        let row = SurrealAuditRepository::row(stored);
        let exposed = row
            .detail
            .as_ref()
            .expect("the read path returns stored detail");
        assert!(exposed.contains("\"tool\":\"search\""), "got: {exposed}");
        assert!(exposed.contains("\"hits\":3"), "got: {exposed}");
        assert!(
            !exposed.contains(fake_key),
            "secret leaked into the read path: {exposed}"
        );
        assert!(
            exposed.contains(phoenix_security::REDACTED),
            "redaction marker missing: {exposed}"
        );
        assert!(
            row.to_event().detail.is_some(),
            "to_event carries the exposed detail"
        );

        let oversized = value(serde_json::json!({ "blob": "x".repeat(2048) }));
        let bounded = SurrealAuditRepository::redacted_detail(Some(oversized))
            .expect("oversized detail still exposes a preview");
        assert!(bounded.len() < 600, "detail is not bounded: {bounded}");
        assert!(bounded.contains("truncated"), "got: {bounded}");
    }

    #[tokio::test]
    async fn owner_scoped_replay_still_works_with_detail() {
        let engine = SurrealEngine::open_in_memory().await.expect("engine opens");
        let repo = SurrealAuditRepository::new(SurrealCoreStore::new(engine));
        let event = AuditEvent::new(
            AuditKind::ToolAction,
            AuditOutcome::Succeeded,
            "replay.with.detail",
            "shared-detail-source",
            7,
        )
        .with_detail(serde_json::json!({"attempt": 1}));

        let first = repo
            .append("owner-a", &event)
            .await
            .expect("owner-a append");
        let mut replay = event.clone();
        replay.detail = Some(serde_json::json!({"attempt": 2}));
        let replayed = repo
            .append("owner-a", &replay)
            .await
            .expect("owner-a replay is idempotent");
        assert_eq!(replayed, first, "replay returns the original sequence");

        let mut other_owner = event.clone();
        other_owner.id = format!("aud_{}", uuid::Uuid::new_v4().simple());
        let other = repo
            .append("owner-b", &other_owner)
            .await
            .expect("another owner can use the same replay key");
        assert!(other > first, "the global cursor stays monotonic");

        assert_eq!(
            repo.list_recent_for_owner("owner-a", 10)
                .await
                .unwrap()
                .len(),
            1,
            "replay did not create a second row"
        );
        assert_eq!(
            repo.list_recent_for_owner("owner-b", 10)
                .await
                .unwrap()
                .len(),
            1
        );
    }
}
