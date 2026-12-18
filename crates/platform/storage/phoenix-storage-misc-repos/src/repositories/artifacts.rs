use crate::{
    artifacts::{content_digest, ArtifactLineage},
    brain::{BrainFileRow, BrainProposalRow, NewBrainProposal},
    ArtifactRepository,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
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

#[derive(Debug, Clone, SurrealValue)]
struct BrainFileRecord {
    id: RecordId,
    record_id: String,
    owner_id: String,
    name: String,
    role: String,
    owns: Option<String>,
    digest: String,
    bytes: i64,
    last_backup_path: Option<String>,
    updated_at: Datetime,
}

#[derive(Debug, Clone, SurrealValue)]
struct BrainProposalRecord {
    id: RecordId,
    record_id: String,
    owner_id: Option<String>,
    target_kind: String,
    target_name: String,
    content: Option<String>,
    diff: Option<String>,
    rationale: String,
    evidence_refs: String,
    confidence: Option<f64>,
    status: String,
    created_at: Datetime,
    decided_at: Option<Datetime>,
    decided_by: Option<String>,
}

#[derive(Clone)]
pub struct SurrealArtifactRepository {
    engine: SurrealEngine,
    owner_id: String,
}

impl SurrealArtifactRepository {
    phoenix_storage_contracts::storage_repo_new!(engine, SurrealEngine);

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

    fn brain_file_key(&self, name: &str) -> String {
        content_digest(
            format!("{}\0{}", self.owner_id, name.trim().to_ascii_lowercase()).as_bytes(),
        )
    }

    fn brain_file_row(record: BrainFileRecord) -> BrainFileRow {
        BrainFileRow {
            id: record.record_id,
            name: record.name,
            role: record.role,
            owns: record.owns,
            digest: record.digest,
            bytes: record.bytes,
            last_backup_path: record.last_backup_path,
            updated_at: record.updated_at.to_string(),
        }
    }

    fn brain_proposal_row(record: BrainProposalRecord) -> BrainProposalRow {
        BrainProposalRow {
            id: record.record_id,
            owner_id: record.owner_id,
            target_kind: record.target_kind,
            target_name: record.target_name,
            content: record.content,
            diff: record.diff,
            rationale: record.rationale,
            evidence_refs: record.evidence_refs,
            confidence: record.confidence,
            status: record.status,
            created_at: record.created_at.to_string(),
            decided_at: record.decided_at.map(|value| value.to_string()),
            decided_by: record.decided_by,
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
        // The run/thread lookups carry the caller's owner so the owner-leading
        // unique indexes (`run_owner_record`, `thread_owner_record`) serve them,
        // and a run/thread id from another owner can never reassign the
        // lineage row's owner.
        let statement = "BEGIN TRANSACTION; LET $run_owner = SELECT VALUE owner_id FROM run WHERE owner_id = $owner AND record_id = $run_key LIMIT 1; LET $thread_owner = SELECT VALUE owner_id FROM thread WHERE owner_id = $owner AND record_id = $thread_key LIMIT 1; LET $effective_owner = IF array::len($run_owner) > 0 { $run_owner[0] } ELSE IF array::len($thread_owner) > 0 { $thread_owner[0] } ELSE { $owner }; LET $guard = UPSERT type::record('artifact_lineage_guard', $guard_id) SET record_id = $guard_id, owner_id = $guard_owner, path = $path, sequence = (sequence ?? 0) + 1, updated_at = time::now() RETURN AFTER; LET $previous = SELECT digest FROM artifact_lineage WHERE owner_id = $effective_owner AND path = $path ORDER BY sequence DESC LIMIT 1; CREATE type::record('artifact_lineage', $id) CONTENT { record_id: $id, owner_id: $effective_owner, thread_id: $thread, run_id: $run, path: $path, kind: $kind, digest: $digest, previous_digest: $previous[0].digest, sequence: $guard[0].sequence, tool: $tool, bytes: $bytes, created_at: time::now() } RETURN AFTER; COMMIT TRANSACTION;";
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

    async fn upsert_brain_file(
        &self,
        name: &str,
        role: &str,
        owns: Option<&str>,
        digest: &str,
        bytes: usize,
        last_backup_path: Option<&str>,
    ) -> Result<BrainFileRow> {
        let name = name.trim();
        if name.is_empty() || name.len() > 255 {
            return Err(PhoenixError::Invalid(
                "a brain file name must be 1-255 bytes".into(),
            ));
        }
        let role = role.trim();
        if role.is_empty() || role.len() > 64 {
            return Err(PhoenixError::Invalid(
                "a brain file role must be 1-64 bytes".into(),
            ));
        }
        let digest = digest.trim();
        if digest.is_empty() || digest.len() > 128 {
            return Err(PhoenixError::Invalid(
                "a brain file digest must be 1-128 bytes".into(),
            ));
        }
        let bytes = i64::try_from(bytes)
            .map_err(|_| PhoenixError::Invalid("brain file byte count is too large".into()))?;
        let key = self.brain_file_key(name);
        let rows: Vec<BrainFileRecord> = self
            .engine
            .query_with(
                "UPSERT type::record('brain_file', $key) CONTENT { record_id: $record_id, owner_id: $owner, name: $name, role: $role, owns: $owns, digest: $digest, bytes: $bytes, last_backup_path: $backup, updated_at: time::now() } RETURN AFTER;",
                vec![
                    ("key", value(key.clone())),
                    ("record_id", value(key)),
                    ("owner", value(self.owner_id.clone())),
                    ("name", value(name.to_owned())),
                    ("role", value(role.to_owned())),
                    ("owns", crate::engine::optional(owns.map(str::to_owned))),
                    ("digest", value(digest.to_owned())),
                    ("bytes", value(bytes)),
                    (
                        "backup",
                        crate::engine::optional(last_backup_path.map(str::to_owned)),
                    ),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let record = rows
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::Storage("brain file upsert returned no record".into()))?;
        Ok(Self::brain_file_row(record))
    }

    async fn list_brain_files(&self) -> Result<Vec<BrainFileRow>> {
        let rows: Vec<BrainFileRecord> = self
            .engine
            .query_with(
                "SELECT * FROM brain_file WHERE owner_id = $owner ORDER BY name ASC LIMIT 500;",
                vec![("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::brain_file_row).collect())
    }

    async fn delete_brain_file(&self, name: &str) -> Result<bool> {
        let key = self.brain_file_key(name);
        let rows: Vec<BrainFileRecord> = self
            .engine
            .query_with(
                "DELETE type::record('brain_file', $key) WHERE owner_id = $owner RETURN BEFORE;",
                vec![("key", value(key)), ("owner", value(self.owner_id.clone()))],
            )
            .await
            .map_err(Self::storage)?;
        Ok(!rows.is_empty())
    }

    async fn create_brain_proposal(&self, proposal: NewBrainProposal) -> Result<BrainProposalRow> {
        let target_kind = proposal.target_kind.trim();
        if target_kind.is_empty() || target_kind.len() > 64 {
            return Err(PhoenixError::Invalid(
                "a brain proposal target kind must be 1-64 bytes".into(),
            ));
        }
        let target_name = proposal.target_name.trim();
        if target_name.is_empty() || target_name.len() > 255 {
            return Err(PhoenixError::Invalid(
                "a brain proposal target name must be 1-255 bytes".into(),
            ));
        }
        if proposal.rationale.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a brain proposal needs a rationale".into(),
            ));
        }
        if let Some(value) = proposal.confidence {
            if !value.is_finite() {
                return Err(PhoenixError::Invalid(
                    "a brain proposal confidence must be finite".into(),
                ));
            }
        }
        let confidence = proposal.confidence.map(|value| value.clamp(0.0, 1.0));
        let evidence_refs = serde_json::to_string(&proposal.evidence_refs)?;
        let id = phoenix_core::EventId::new().to_string();
        let owner = self.owner_id.clone();
        let rows: Vec<BrainProposalRecord> = self
            .engine
            .query_with(
                "CREATE type::record('brain_proposal', $id) CONTENT { record_id: $id, owner_id: $owner, target_kind: $kind, target_name: $name, content: $content, diff: $diff, rationale: $rationale, evidence_refs: $refs, confidence: $confidence, status: 'pending', created_at: time::now(), decided_at: NONE, decided_by: NONE } RETURN AFTER;",
                vec![
                    ("id", value(id.clone())),
                    ("owner", value(owner)),
                    ("kind", value(target_kind.to_owned())),
                    ("name", value(target_name.to_owned())),
                    ("content", crate::engine::optional(proposal.content.clone())),
                    ("diff", crate::engine::optional(proposal.diff.clone())),
                    ("rationale", value(proposal.rationale.clone())),
                    ("refs", value(evidence_refs)),
                    ("confidence", crate::engine::optional(confidence)),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let record = rows.into_iter().next().ok_or_else(|| {
            PhoenixError::Storage("brain proposal insert returned no record".into())
        })?;
        Ok(Self::brain_proposal_row(record))
    }

    async fn list_brain_proposals(
        &self,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BrainProposalRow>> {
        let limit = limit.clamp(1, 500) as i64;
        let (statement, status_value) = match status {
            Some(status) => (
                "SELECT * FROM brain_proposal WHERE owner_id = $owner AND status = $status ORDER BY created_at DESC LIMIT $limit;",
                Some(value(status.to_owned())),
            ),
            None => (
                "SELECT * FROM brain_proposal WHERE owner_id = $owner ORDER BY created_at DESC LIMIT $limit;",
                None,
            ),
        };
        let mut params: Vec<crate::engine::Param> = vec![
            ("owner", value(self.owner_id.clone())),
            ("limit", value(limit)),
        ];
        if let Some(status) = status_value {
            params.push(("status", status));
        }
        let rows: Vec<BrainProposalRecord> = self
            .engine
            .query_with(statement, params)
            .await
            .map_err(Self::storage)?;
        Ok(rows.into_iter().map(Self::brain_proposal_row).collect())
    }

    async fn decide_brain_proposal(
        &self,
        id: &str,
        decision: &str,
        decided_by: Option<&str>,
    ) -> Result<BrainProposalRow> {
        let decision = decision.trim().to_ascii_lowercase();
        if decision != "approved" && decision != "rejected" {
            return Err(PhoenixError::Invalid(
                "a brain proposal decision must be approved or rejected".into(),
            ));
        }
        let id = id.trim();
        if id.is_empty() || id.len() > 128 {
            return Err(PhoenixError::Invalid(
                "invalid brain proposal identifier".into(),
            ));
        }
        let rows: Vec<BrainProposalRecord> = self
            .engine
            .query_with(
                "UPDATE type::record('brain_proposal', $id) SET status = $status, decided_at = time::now(), decided_by = $decided_by WHERE owner_id = $owner RETURN AFTER;",
                vec![
                    ("id", value(id.to_owned())),
                    ("status", value(decision)),
                    (
                        "decided_by",
                        crate::engine::optional(decided_by.map(str::to_owned)),
                    ),
                    ("owner", value(self.owner_id.clone())),
                ],
            )
            .await
            .map_err(Self::storage)?;
        let record = rows
            .into_iter()
            .next()
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "brain proposal",
                id: id.to_owned(),
            })?;
        Ok(Self::brain_proposal_row(record))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, SurrealValue)]
    struct StoredLineageOwner {
        owner_id: String,
        run_id: Option<String>,
        thread_id: Option<String>,
    }

    async fn seed_run_and_thread(engine: &SurrealEngine, owner: &str, run: &str, thread: &str) {
        engine
            .execute_with(
                "CREATE thread SET record_id = $thread, owner_id = $owner, created_at = time::now(), updated_at = time::now();",
                vec![
                    ("thread", value(thread.to_owned())),
                    ("owner", value(owner.to_owned())),
                ],
            )
            .await
            .expect("thread row");
        engine
            .execute_with(
                "CREATE run SET record_id = $run, owner_id = $owner, state = 'running', started_at = time::now(), steps = 0, created_at = time::now();",
                vec![
                    ("run", value(run.to_owned())),
                    ("owner", value(owner.to_owned())),
                ],
            )
            .await
            .expect("run row");
    }

    async fn stored_lineage(engine: &SurrealEngine, id: &str) -> StoredLineageOwner {
        let rows: Vec<StoredLineageOwner> = engine
            .query_with(
                "SELECT owner_id, run_id, thread_id FROM artifact_lineage WHERE record_id = $id LIMIT 1;",
                vec![("id", value(id.to_owned()))],
            )
            .await
            .expect("stored lineage is readable");
        rows.into_iter().next().expect("lineage row exists")
    }

    #[tokio::test]
    async fn a_foreign_run_id_never_reassigns_lineage_ownership() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let run = RunId::new();
        let thread = ThreadId::new();
        seed_run_and_thread(&engine, "owner-b", &run.to_string(), &thread.to_string()).await;
        let repository = SurrealArtifactRepository::new(engine.clone(), "owner-a");

        let lineage = repository
            .record_artifact_lineage(
                Some(thread),
                Some(run),
                "note.txt",
                "file",
                b"hello",
                Some("fs_write"),
            )
            .await
            .expect("lineage is recorded");

        let stored = stored_lineage(&engine, &lineage.id).await;
        assert_eq!(
            stored.owner_id, "owner-a",
            "a foreign run/thread id must never adopt owner-b's scope"
        );
    }

    #[tokio::test]
    async fn an_owned_run_keeps_its_lineage_link() {
        let engine = SurrealEngine::open_isolated().await.expect("engine opens");
        let run = RunId::new();
        let thread = ThreadId::new();
        seed_run_and_thread(&engine, "owner-a", &run.to_string(), &thread.to_string()).await;
        let repository = SurrealArtifactRepository::new(engine.clone(), "owner-a");

        let lineage = repository
            .record_artifact_lineage(
                Some(thread.clone()),
                Some(run.clone()),
                "note.txt",
                "file",
                b"hello",
                Some("fs_write"),
            )
            .await
            .expect("lineage is recorded");

        let stored = stored_lineage(&engine, &lineage.id).await;
        assert_eq!(stored.owner_id, "owner-a");
        assert_eq!(stored.run_id, Some(run.to_string()));
        assert_eq!(stored.thread_id, Some(thread.to_string()));
        let by_run = repository
            .list_run_artifacts(run, 10)
            .await
            .expect("run artifacts list");
        assert_eq!(by_run.len(), 1);
    }
}
