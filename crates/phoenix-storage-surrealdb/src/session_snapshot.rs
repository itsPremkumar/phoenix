//! SurrealDB adapter for session snapshots and import adapters.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_storage::session_snapshot::{
    snapshot_checksum, validate_snapshot_state, ImportRecord, SessionSnapshot,
    SessionSnapshotRepository, SNAPSHOT_FORMAT_VERSION,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{optional, value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct SessionSnapshotRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    session_id: String,
    goal_id: Option<String>,
    version: i64,
    state: String,
    checksum: String,
    current: bool,
    created_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct SnapshotImportRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    adapter: String,
    external_id: Option<String>,
    normalized_state: String,
    findings: Vec<String>,
    review: String,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealSessionSnapshotRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealSessionSnapshotRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }

    fn row(record: SessionSnapshotRecord) -> SessionSnapshot {
        SessionSnapshot {
            record_id: record.record_id,
            session_id: record.session_id,
            goal_id: record.goal_id,
            version: record.version,
            state: record.state,
            checksum: record.checksum,
            current: record.current,
            created_at: record.created_at.to_string(),
        }
    }

    fn import_row(record: SnapshotImportRecord) -> ImportRecord {
        ImportRecord {
            record_id: record.record_id,
            adapter: record.adapter,
            external_id: record.external_id,
            normalized_state: record.normalized_state,
            findings: record.findings,
            review: record.review,
            created_at: record.created_at.to_string(),
        }
    }
}

#[async_trait]
impl SessionSnapshotRepository for SurrealSessionSnapshotRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SessionSnapshotRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn save_snapshot(
        &self,
        session_id: &str,
        goal_id: Option<&str>,
        version: i64,
        state: &str,
    ) -> Result<SessionSnapshot> {
        validate_snapshot_state(state)?;
        let checksum = snapshot_checksum(state);
        self.engine
            .query_with::<serde_json::Value>(
                "UPDATE session_snapshot SET current = false WHERE owner_id = $owner AND session_id = $session AND current = true;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("session", value(session_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<SessionSnapshotRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('session_snapshot', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    session_id: $session,
                    goal_id: $goal,
                    version: $version,
                    state: $state,
                    checksum: $checksum,
                    current: true,
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("session", value(session_id.to_owned())),
                    ("goal", optional(goal_id.map(str::to_owned))),
                    ("version", value(version.max(1))),
                    ("state", value(state.to_owned())),
                    ("checksum", value(checksum)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::row)
            .ok_or_else(|| PhoenixError::Storage("snapshot save returned no record".into()))
    }

    async fn current_snapshot(&self, session_id: &str) -> Result<Option<SessionSnapshot>> {
        let rows: Vec<SessionSnapshotRecord> = self
            .engine
            .query_with(
                "SELECT * FROM session_snapshot WHERE owner_id = $owner AND session_id = $session AND current = true LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("session", value(session_id.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(Self::row))
    }

    async fn list_snapshots(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<SessionSnapshot>> {
        let limit = limit.clamp(1, 500) as i64;
        let rows: Vec<SessionSnapshotRecord> = self
            .engine
            .query_with(
                "SELECT * FROM session_snapshot WHERE owner_id = $owner AND session_id = $session ORDER BY created_at DESC LIMIT $limit;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("session", value(session_id.to_owned())),
                    ("limit", value(limit)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn record_import(
        &self,
        adapter: &str,
        external_id: Option<&str>,
        normalized_state: &str,
        findings: &[String],
    ) -> Result<ImportRecord> {
        validate_snapshot_state(normalized_state)?;
        let id = phoenix_core::EventId::new().to_string();
        let records: Vec<SnapshotImportRecord> = self
            .engine
            .query_with(
                r#"
                CREATE type::record('snapshot_import', $id) CONTENT {
                    record_id: $id,
                    owner_id: $owner,
                    adapter: $adapter,
                    external_id: $external,
                    normalized_state: $state,
                    findings: $findings,
                    review: 'pending',
                    created_at: time::now()
                } RETURN AFTER;
                "#,
                vec![
                    ("id", value(id)),
                    ("owner", value(self.owner_id.clone())),
                    ("adapter", value(adapter.to_owned())),
                    ("external", optional(external_id.map(str::to_owned))),
                    ("state", value(normalized_state.to_owned())),
                    ("findings", value(findings.to_vec())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        records
            .into_iter()
            .next()
            .map(Self::import_row)
            .ok_or_else(|| PhoenixError::Storage("import record returned no record".into()))
    }

    async fn resolve_import(&self, import_id: &str, decision: &str) -> Result<ImportRecord> {
        if decision != "accepted" && decision != "rejected" {
            return Err(PhoenixError::Invalid(format!(
                "import decision must be accepted|rejected, got {decision:?}"
            )));
        }
        let updated: Vec<SnapshotImportRecord> = self
            .engine
            .query_with(
                "UPDATE type::record('snapshot_import', $id) SET review = $review RETURN AFTER;",
                vec![
                    ("id", value(import_id.to_owned())),
                    ("review", value(decision.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        updated
            .into_iter()
            .next()
            .map(Self::import_row)
            .ok_or_else(|| PhoenixError::Storage("resolve_import returned no record".into()))
    }
}

#[allow(dead_code)]
fn _default_version() -> i64 {
    SNAPSHOT_FORMAT_VERSION
}
