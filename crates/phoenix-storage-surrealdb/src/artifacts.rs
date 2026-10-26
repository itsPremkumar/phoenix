//! Owner-scoped, hash-linked artifact provenance in SurrealDB.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use phoenix_storage::{
    artifacts::{content_digest, ArtifactLineage},
    ArtifactRepository,
};
use std::sync::Arc;
use surrealdb::types::{Datetime, RecordId, SurrealValue};

use crate::engine::{value, SurrealEngine};

#[derive(Debug, Clone, SurrealValue)]
struct ArtifactRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    thread_id: Option<String>,
    run_id: Option<String>,
    path: String,
    kind: String,
    digest: String,
    previous_digest: Option<String>,
    sequence: i64,
    tool: Option<String>,
    bytes: i64,
    created_at: Datetime,
}

#[derive(Clone)]
pub struct SurrealArtifactRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealArtifactRepository {
    pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        Self {
            engine,
            owner_id: owner_id.into(),
        }
    }

    fn row(record: ArtifactRecord) -> ArtifactLineage {
        ArtifactLineage {
            id: record.record_id,
            thread_id: record.thread_id,
            run_id: record.run_id,
            path: record.path,
            kind: record.kind,
            digest: record.digest,
            previous_digest: record.previous_digest,
            tool: record.tool,
            bytes: record.bytes,
            created_at: record.created_at.to_string(),
        }
    }

    fn storage(error: impl std::fmt::Display) -> PhoenixError {
        PhoenixError::Storage(error.to_string())
    }
}

#[async_trait]
impl ArtifactRepository for SurrealArtifactRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ArtifactRepository> {
        Arc::new(Self::new(self.engine.clone(), owner_id.to_owned()))
    }

    async fn record_artifact_lineage(
        &self,
        thread_id: Option<ThreadId>,
        run_id: Option<RunId>,
        path: &str,
        kind: &str,
        content: &[u8],
        tool: Option<&str>,
    ) -> Result<ArtifactLineage> {
        let path = path.trim();
        if path.is_empty() {
            return Err(PhoenixError::Invalid("an artifact needs a path".into()));
        }
        if path.len() > 4096 {
            return Err(PhoenixError::Invalid(
                "an artifact path must be at most 4096 bytes".into(),
            ));
        }
        let kind = kind.trim();
        if kind.is_empty() || kind.len() > 64 {
            return Err(PhoenixError::Invalid(
                "an artifact kind must be 1-64 bytes".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let digest = content_digest(content);
        let thread = thread_id.map(|id| id.to_string());
        let run = run_id.map(|id| id.to_string());
        let tool = tool.map(str::to_owned);
        let guard_id = content_digest(format!("{}\0{}", self.owner_id, path).as_bytes());
        let statement = "BEGIN TRANSACTION; LET $run_owner = SELECT VALUE owner_id FROM run WHERE record_id = $run_key LIMIT 1; LET $thread_owner = SELECT VALUE owner_id FROM thread WHERE record_id = $thread_key LIMIT 1; LET $effective_owner = IF array::len($run_owner) > 0 { $run_owner[0] } ELSE IF array::len($thread_owner) > 0 { $thread_owner[0] } ELSE { $owner }; LET $guard = UPSERT type::record('artifact_lineage_guard', $guard_id) SET record_id = $guard_id, owner_id = $guard_owner, path = $path, sequence = (sequence ?? 0) + 1, updated_at = time::now() RETURN AFTER; LET $previous = SELECT digest FROM artifact_lineage WHERE owner_id = $effective_owner AND path = $path ORDER BY sequence DESC LIMIT 1; CREATE type::record('artifact_lineage', $id) CONTENT { record_id: $id, owner_id: $effective_owner, thread_id: $thread, run_id: $run, path: $path, kind: $kind, digest: $digest, previous_digest: $previous[0].digest, sequence: $guard[0].sequence, tool: $tool, bytes: $bytes, created_at: time::now() } RETURN AFTER; COMMIT TRANSACTION;";
        let records: Vec<ArtifactRecord> = self
            .engine
            .query_with_at(
                statement,
                vec![
                    ("id", value(id.clone())),
                    ("owner", value(self.owner_id.clone())),
                    ("guard_owner", value(self.owner_id.clone())),
                    ("guard_id", value(guard_id)),
                    ("run_key", value(run.clone().unwrap_or_default())),
                    ("thread_key", value(thread.clone().unwrap_or_default())),
                    ("thread", crate::engine::optional(thread.clone())),
                    ("run", crate::engine::optional(run.clone())),
                    ("path", value(path.to_owned())),
                    ("kind", value(kind.to_owned())),
                    ("digest", value(digest.clone())),
                    ("tool", crate::engine::optional(tool.clone())),
                    ("bytes", value(content.len() as i64)),
                ],
                6,
            )
            .await
            .map_err(Self::storage)?;
        let record = records.into_iter().next().ok_or_else(|| {
            PhoenixError::Storage("artifact lineage insert returned no record".into())
        })?;
        Ok(Self::row(record))
    }

    async fn latest_artifact_digest(&self, path: &str) -> Result<Option<String>> {
        let rows: Vec<ArtifactRecord> = self.engine.query_with(
            "SELECT * FROM artifact_lineage WHERE owner_id = $owner AND path = $path ORDER BY sequence DESC LIMIT 1;",
            vec![("owner", value(self.owner_id.clone())), ("path", value(path.to_owned()))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().next().map(|row| row.digest))
    }

    async fn contains_artifact_digest(&self, path: &str, digest: &str) -> Result<bool> {
        let rows: Vec<String> = self
            .engine
            .query_with(
                "SELECT VALUE record_id FROM artifact_lineage WHERE owner_id = $owner AND path = $path AND digest = $digest LIMIT 1;",
                vec![
                    ("owner", value(self.owner_id.clone())),
                    ("path", value(path.to_owned())),
                    ("digest", value(digest.to_owned())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }

    async fn list_artifact_lineage(
        &self,
        path: &str,
        limit: usize,
    ) -> Result<Vec<ArtifactLineage>> {
        let limit = limit.clamp(1, 500) as i64;
        let rows: Vec<ArtifactRecord> = self.engine.query_with(
            "SELECT * FROM artifact_lineage WHERE owner_id = $owner AND path = $path ORDER BY sequence ASC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("path", value(path.to_owned())), ("limit", value(limit))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }

    async fn list_run_artifacts(
        &self,
        run_id: RunId,
        limit: usize,
    ) -> Result<Vec<ArtifactLineage>> {
        let limit = limit.clamp(1, 500) as i64;
        let rows: Vec<ArtifactRecord> = self.engine.query_with(
            "SELECT * FROM artifact_lineage WHERE owner_id = $owner AND run_id = $run ORDER BY created_at DESC LIMIT $limit;",
            vec![("owner", value(self.owner_id.clone())), ("run", value(run_id.to_string())), ("limit", value(limit))],
        ).await.map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::row).collect())
    }
}
