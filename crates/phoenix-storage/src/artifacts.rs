//! Artifact lineage: hash-linked provenance for the files an agent produces.
//!
//! Every write an agent makes is recorded as one row: the SHA-256 of the content that was
//! written, the digest of the content that was there before, and the run, thread and tool
//! that produced it. The chain is what makes an artifact auditable — a file's current
//! content can be traced back through every version that preceded it, with the writes that
//! happened in between.

use phoenix_core::{PhoenixError, Result, RunId, ThreadId};
use rusqlite::{Row, params};
use sha2::{Digest, Sha256};

/// One recorded write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactLineage {
    /// The identifier of the record.
    pub id: String,
    /// The thread the write belongs to.
    pub thread_id: Option<String>,
    /// The run the write belongs to.
    pub run_id: Option<String>,
    /// The workspace-relative path that was written.
    pub path: String,
    /// What kind of artifact it is: `file`, `patch`, `report` or `code`.
    pub kind: String,
    /// The SHA-256 of the content that was written.
    pub digest: String,
    /// The SHA-256 of the content that was there before, when there was one.
    pub previous_digest: Option<String>,
    /// The tool that made the write.
    pub tool: Option<String>,
    /// The size of the written content in bytes.
    pub bytes: i64,
    /// When the write happened.
    pub created_at: String,
}

const ARTIFACT_COLUMNS: &str =
    "id, thread_id, run_id, path, kind, digest, previous_digest, tool, bytes, created_at";

fn artifact_row(row: &Row<'_>) -> rusqlite::Result<ArtifactLineage> {
    Ok(ArtifactLineage {
        id: row.get(0)?,
        thread_id: row.get(1)?,
        run_id: row.get(2)?,
        path: row.get(3)?,
        kind: row.get(4)?,
        digest: row.get(5)?,
        previous_digest: row.get(6)?,
        tool: row.get(7)?,
        bytes: row.get(8)?,
        created_at: row.get(9)?,
    })
}

/// The SHA-256 of a piece of content.
pub fn content_digest(content: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content);
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl crate::Store {
    /// Record one write of one path.
    ///
    /// The previous digest is read from the path's own chain, so the caller cannot claim a
    /// lineage the store did not observe.
    pub async fn record_artifact_lineage(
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
        if path.len() > 4_096 {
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
        let digest = content_digest(content);
        let previous_digest = self.latest_artifact_digest(path).await?;
        let id = phoenix_core::EventId::new().to_string();
        let created_at = chrono::Utc::now().to_rfc3339();
        let bytes = content.len() as i64;
        let thread = thread_id.map(|id| id.to_string());
        let run = run_id.map(|id| id.to_string());
        let path = path.to_string();
        let kind = kind.to_string();
        let tool = tool.map(|tool| tool.to_string());
        let stored_id = id.clone();
        let stored_digest = digest.clone();
        let stored_previous = previous_digest.clone();
        let stored_path = path.clone();
        let stored_kind = kind.clone();
        let stored_tool = tool.clone();
        let stored_created_at = created_at.clone();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO artifact_lineage (id, thread_id, run_id, path, kind, digest, previous_digest, tool, bytes, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                        params![
                            stored_id,
                            thread,
                            run,
                            stored_path,
                            stored_kind,
                            stored_digest,
                            stored_previous,
                            stored_tool,
                            bytes,
                            stored_created_at,
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))??;
        Ok(ArtifactLineage {
            id,
            thread_id: thread_id.map(|id| id.to_string()),
            run_id: run_id.map(|id| id.to_string()),
            path,
            kind,
            digest,
            previous_digest,
            tool,
            bytes,
            created_at,
        })
    }

    /// The digest of the most recent write of a path.
    pub async fn latest_artifact_digest(&self, path: &str) -> Result<Option<String>> {
        let pool = self.pool.clone();
        let path = path.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare("SELECT digest FROM artifact_lineage WHERE path = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let mut rows = statement
                    .query(params![path])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                match rows
                    .next()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                {
                    Some(row) => Ok(Some(
                        row.get(0)
                            .map_err(|error| PhoenixError::Storage(error.to_string()))?,
                    )),
                    None => Ok(None),
                }
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The lineage of one path, oldest write first.
    pub async fn list_artifact_lineage(
        &self,
        path: &str,
        limit: usize,
    ) -> Result<Vec<ArtifactLineage>> {
        let pool = self.pool.clone();
        let path = path.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ARTIFACT_COLUMNS} FROM artifact_lineage WHERE path = ?1 ORDER BY created_at ASC, rowid ASC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![path, limit.clamp(1, 500) as i64], artifact_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The artifacts written by one run, newest first.
    pub async fn list_run_artifacts(
        &self,
        run_id: RunId,
        limit: usize,
    ) -> Result<Vec<ArtifactLineage>> {
        let pool = self.pool.clone();
        let run = run_id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(&format!(
                        "SELECT {ARTIFACT_COLUMNS} FROM artifact_lineage WHERE run_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2"
                    ))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![run, limit.clamp(1, 500) as i64], artifact_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn every_write_is_linked_to_the_one_before_it() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("artifacts.db")).unwrap();
        let thread = ThreadId::new();
        let run = RunId::new();

        let first = store
            .record_artifact_lineage(
                Some(thread),
                Some(run),
                "notes.md",
                "file",
                b"first",
                Some("fs_write"),
            )
            .await
            .unwrap();
        assert_eq!(first.previous_digest, None);
        assert_eq!(first.digest, content_digest(b"first"));

        let second = store
            .record_artifact_lineage(
                Some(thread),
                Some(run),
                "notes.md",
                "file",
                b"second",
                Some("apply_patch"),
            )
            .await
            .unwrap();
        assert_eq!(second.previous_digest, Some(first.digest.clone()));

        let chain = store.list_artifact_lineage("notes.md", 10).await.unwrap();
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].digest, first.digest);
        assert_eq!(chain[1].previous_digest, Some(first.digest));

        let by_run = store.list_run_artifacts(run, 10).await.unwrap();
        assert_eq!(by_run.len(), 2);
    }

    #[tokio::test]
    async fn an_artifact_without_a_path_is_refused() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("artifacts.db")).unwrap();
        assert!(
            store
                .record_artifact_lineage(None, None, "  ", "file", b"x", None)
                .await
                .is_err()
        );
    }
}
