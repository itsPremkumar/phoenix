//! The workspace directive surface: what Phoenix knows about the brain files, and the
//! review queue for changes proposed to them.
//!
//! The files themselves live on disk — they are documents the operator edits. The table
//! records the role, the ownership line and the digest, so the HTTP API, the CLI and the
//! agent all report the same view and can tell whether a file changed underneath them.

use phoenix_core::{PhoenixError, Result};

/// What Phoenix knows about one brain file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainFileRow {
    pub id: String,
    pub name: String,
    /// `core` or `contextual`.
    pub role: String,
    pub owns: Option<String>,
    /// The SHA-256 of the contents when the row was written.
    pub digest: String,
    pub bytes: i64,
    pub last_backup_path: Option<String>,
    pub updated_at: String,
}

/// A proposed change to a directive file.
#[derive(Debug, Clone, PartialEq)]
pub struct BrainProposalRow {
    pub id: String,
    pub owner_id: Option<String>,
    /// `brain_file`, `skill`, `command` or `tool`.
    pub target_kind: String,
    pub target_name: String,
    pub content: Option<String>,
    pub diff: Option<String>,
    pub rationale: String,
    /// The feedback evidence the proposal rests on, as a JSON array of event ids.
    pub evidence_refs: String,
    pub confidence: f64,
    /// `pending`, `approved`, `rejected` or `applied`.
    pub status: String,
    pub created_at: String,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
}

/// A proposal to create.
#[derive(Debug, Clone, Default)]
pub struct NewBrainProposal {
    pub owner_id: Option<String>,
    pub target_kind: String,
    pub target_name: String,
    pub content: Option<String>,
    pub diff: Option<String>,
    pub rationale: String,
    pub evidence_refs: Vec<String>,
    pub confidence: f64,
}

impl crate::Store {
    /// Record what Phoenix knows about a brain file.
    ///
    /// The row is keyed by the file name, so re-recording the same file updates it rather
    /// than accumulating duplicates.
    pub async fn upsert_brain_file(
        &self,
        name: &str,
        role: &str,
        owns: Option<&str>,
        digest: &str,
        bytes: usize,
        last_backup_path: Option<&str>,
    ) -> Result<BrainFileRow> {
        let id = phoenix_core::EventId::new().to_string();
        let name = name.to_string();
        let role = role.to_string();
        let owns = owns.map(|value| value.to_string());
        let digest = digest.to_string();
        let bytes = bytes as i64;
        let last_backup_path = last_backup_path.map(|value| value.to_string());
        let pool = self.pool.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO brain_files(id, name, role, owns, digest, bytes, \
                         last_backup_path, updated_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, datetime('now')) \
                         ON CONFLICT(name) DO UPDATE SET role = ?3, owns = ?4, digest = ?5, \
                         bytes = ?6, last_backup_path = ?7, updated_at = datetime('now')",
                        rusqlite::params![
                            id,
                            name,
                            role,
                            owns,
                            digest,
                            bytes,
                            last_backup_path
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, name, role, owns, digest, bytes, last_backup_path, updated_at \
                         FROM brain_files WHERE name = ?1",
                        rusqlite::params![name],
                        |row| {
                            Ok(BrainFileRow {
                                id: row.get(0)?,
                                name: row.get(1)?,
                                role: row.get(2)?,
                                owns: row.get(3)?,
                                digest: row.get(4)?,
                                bytes: row.get(5)?,
                                last_backup_path: row.get(6)?,
                                updated_at: row.get(7)?,
                            })
                        },
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The brain files Phoenix knows about.
    pub async fn list_brain_files(&self) -> Result<Vec<BrainFileRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, name, role, owns, digest, bytes, last_backup_path, updated_at \
                         FROM brain_files ORDER BY role ASC, name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map([], |row| {
                        Ok(BrainFileRow {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            role: row.get(2)?,
                            owns: row.get(3)?,
                            digest: row.get(4)?,
                            bytes: row.get(5)?,
                            last_backup_path: row.get(6)?,
                            updated_at: row.get(7)?,
                        })
                    })
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Forget a brain file.
    pub async fn delete_brain_file(&self, name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let removed = connection
                    .execute(
                        "DELETE FROM brain_files WHERE name = ?1",
                        rusqlite::params![name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(removed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// File a proposal to change a directive file.
    pub async fn create_brain_proposal(
        &self,
        proposal: NewBrainProposal,
    ) -> Result<BrainProposalRow> {
        if proposal.rationale.trim().is_empty() {
            return Err(PhoenixError::Invalid(
                "a proposal needs a rationale".into(),
            ));
        }
        let id = phoenix_core::EventId::new().to_string();
        let owner_id = proposal.owner_id.clone();
        let target_kind = proposal.target_kind.clone();
        let target_name = proposal.target_name.clone();
        let content = proposal.content.clone();
        let diff = proposal.diff.clone();
        let rationale = proposal.rationale.clone();
        let evidence_refs = serde_json::to_string(&proposal.evidence_refs)
            .unwrap_or_else(|_| "[]".to_string());
        let confidence = proposal.confidence.clamp(0.0, 1.0);
        let pool = self.pool.clone();

        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                connection
                    .execute(
                        "INSERT INTO brain_proposals(id, owner_id, target_kind, target_name, \
                         content, diff, rationale, evidence_refs, confidence, status, created_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending', datetime('now'))",
                        rusqlite::params![
                            id,
                            owner_id,
                            target_kind,
                            target_name,
                            content,
                            diff,
                            rationale,
                            evidence_refs,
                            confidence
                        ],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                connection
                    .query_row(
                        "SELECT id, owner_id, target_kind, target_name, content, diff, rationale, \
                         evidence_refs, confidence, status, created_at, decided_at, decided_by \
                         FROM brain_proposals WHERE id = ?1",
                        rusqlite::params![id],
                        |row| brain_proposal_from_row(row),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// The proposals, newest first.
    pub async fn list_brain_proposals(
        &self,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BrainProposalRow>> {
        let pool = self.pool.clone();
        let status = status.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let mut statement = connection
                    .prepare(
                        "SELECT id, owner_id, target_kind, target_name, content, diff, rationale, \
                         evidence_refs, confidence, status, created_at, decided_at, decided_by \
                         FROM brain_proposals WHERE (?1 IS NULL OR status = ?1) \
                         ORDER BY created_at DESC, id DESC LIMIT ?2",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(
                        rusqlite::params![status, limit.clamp(1, 500) as i64],
                        |row| brain_proposal_from_row(row),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Decide a proposal.
    ///
    /// A proposal may only be decided once: a second decision is refused rather than
    /// overwriting the first, so an approval cannot be rewritten after the fact.
    pub async fn decide_brain_proposal(
        &self,
        id: &str,
        decision: &str,
        decided_by: Option<&str>,
    ) -> Result<BrainProposalRow> {
        if !matches!(decision, "approved" | "rejected" | "applied") {
            return Err(PhoenixError::Invalid(format!(
                "{decision:?} is not a proposal decision"
            )));
        }
        let pool = self.pool.clone();
        let id = id.to_string();
        let decision = decision.to_string();
        let decided_by = decided_by.map(|value| value.to_string());
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let changed = connection
                    .execute(
                        "UPDATE brain_proposals SET status = ?2, decided_at = datetime('now'), \
                         decided_by = ?3 WHERE id = ?1 AND status = 'pending'",
                        rusqlite::params![id, decision, decided_by],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if changed == 0 {
                    return Err(PhoenixError::Invalid(
                        "the proposal is not pending; it has already been decided".into(),
                    ));
                }
                connection
                    .query_row(
                        "SELECT id, owner_id, target_kind, target_name, content, diff, rationale, \
                         evidence_refs, confidence, status, created_at, decided_at, decided_by \
                         FROM brain_proposals WHERE id = ?1",
                        rusqlite::params![id],
                        |row| brain_proposal_from_row(row),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

/// Read a proposal row.
fn brain_proposal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BrainProposalRow> {
    Ok(BrainProposalRow {
        id: row.get(0)?,
        owner_id: row.get(1)?,
        target_kind: row.get(2)?,
        target_name: row.get(3)?,
        content: row.get(4)?,
        diff: row.get(5)?,
        rationale: row.get(6)?,
        evidence_refs: row.get(7)?,
        confidence: row.get(8)?,
        status: row.get(9)?,
        created_at: row.get(10)?,
        decided_at: row.get(11)?,
        decided_by: row.get(12)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn a_brain_file_is_upserted_rather_than_duplicated() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("brain.db")).unwrap();
        store
            .upsert_brain_file("AGENTS.md", "core", Some("the hard rules"), "abc", 10, None)
            .await
            .unwrap();
        let second = store
            .upsert_brain_file("AGENTS.md", "core", Some("the hard rules"), "def", 20, None)
            .await
            .unwrap();
        assert_eq!(second.digest, "def");
        let all = store.list_brain_files().await.unwrap();
        assert_eq!(all.len(), 1);
    }

    #[tokio::test]
    async fn a_proposal_is_filed_and_decided_once() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("brain.db")).unwrap();
        let proposal = store
            .create_brain_proposal(NewBrainProposal {
                target_kind: "brain_file".into(),
                target_name: "AGENTS.md".into(),
                content: Some("new body".into()),
                rationale: "the tool failed three times".into(),
                evidence_refs: vec!["e1".into(), "e2".into()],
                confidence: 0.8,
                ..NewBrainProposal::default()
            })
            .await
            .unwrap();
        assert_eq!(proposal.status, "pending");

        let decided = store
            .decide_brain_proposal(&proposal.id, "approved", Some("operator"))
            .await
            .unwrap();
        assert_eq!(decided.status, "approved");

        // A second decision is refused.
        assert!(store
            .decide_brain_proposal(&proposal.id, "rejected", Some("operator"))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_proposal_without_a_rationale_is_rejected() {
        let dir = tempdir().unwrap();
        let store = crate::Store::new(&dir.path().join("brain.db")).unwrap();
        assert!(store
            .create_brain_proposal(NewBrainProposal {
                target_kind: "brain_file".into(),
                target_name: "AGENTS.md".into(),
                rationale: "  ".into(),
                ..NewBrainProposal::default()
            })
            .await
            .is_err());
    }
}
