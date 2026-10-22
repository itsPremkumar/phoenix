//! Versioned, reviewable skill content.
//!
//! Bot generated skill changes are persisted as proposals. Only an explicit review inserts an
//! immutable active revision; rollback also appends a revision instead of rewriting history.

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use phoenix_core::{EventId, PhoenixError, Result};

use crate::store::Store;

const MAX_NAME_BYTES: usize = 64;
const MAX_DESCRIPTION_BYTES: usize = 512;
const MAX_INSTRUCTIONS_BYTES: usize = 64 * 1024;
const MAX_RATIONALE_BYTES: usize = 8 * 1024;
const MAX_EVIDENCE_BYTES: usize = 32 * 1024;
const MAX_REVIEW_NOTE_BYTES: usize = 8 * 1024;
const MAX_PROPOSER_BYTES: usize = 128;
const MAX_LIST_LIMIT: usize = 500;

const REVISION_COLUMNS: &str =
    "name, revision, description, instructions, source, author, note, created_at";
const PROPOSAL_COLUMNS: &str = "id, name, base_revision, description, instructions, rationale, evidence, proposer, state, reviewer, review_note, created_at, reviewed_at";

#[derive(Debug, Clone, Serialize)]
pub struct SkillRevisionRow {
    pub name: String,
    pub revision: i64,
    pub description: String,
    pub instructions: String,
    pub source: String,
    pub author: String,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillProposalRow {
    pub id: String,
    pub name: String,
    pub base_revision: i64,
    pub description: String,
    pub instructions: String,
    pub rationale: String,
    pub evidence: Option<String>,
    pub proposer: String,
    pub state: String,
    pub reviewer: Option<String>,
    pub review_note: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
}

fn revision_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SkillRevisionRow> {
    Ok(SkillRevisionRow {
        name: row.get(0)?,
        revision: row.get(1)?,
        description: row.get(2)?,
        instructions: row.get(3)?,
        source: row.get(4)?,
        author: row.get(5)?,
        note: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn proposal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SkillProposalRow> {
    Ok(SkillProposalRow {
        id: row.get(0)?,
        name: row.get(1)?,
        base_revision: row.get(2)?,
        description: row.get(3)?,
        instructions: row.get(4)?,
        rationale: row.get(5)?,
        evidence: row.get(6)?,
        proposer: row.get(7)?,
        state: row.get(8)?,
        reviewer: row.get(9)?,
        review_note: row.get(10)?,
        created_at: row.get(11)?,
        reviewed_at: row.get(12)?,
    })
}

fn validate_text(value: &str, name: &str, max_bytes: usize, allow_empty: bool) -> Result<()> {
    if (!allow_empty && value.trim().is_empty()) || value.len() > max_bytes {
        return Err(PhoenixError::Invalid(format!(
            "{name} must be {} and at most {max_bytes} bytes",
            if allow_empty { "be" } else { "non-empty" }
        )));
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > MAX_NAME_BYTES
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(PhoenixError::Invalid(format!(
            "skill name must be a 1–{MAX_NAME_BYTES} byte ASCII identifier"
        )));
    }
    Ok(())
}

impl Store {
    /// Return the current approved revision for each managed skill.
    pub async fn list_active_skills(&self, limit: usize) -> Result<Vec<SkillRevisionRow>> {
        let pool = self.pool.clone();
        let limit = limit.clamp(1, MAX_LIST_LIMIT) as i64;
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {REVISION_COLUMNS} FROM skill_revisions r WHERE revision = (SELECT MAX(r2.revision) FROM skill_revisions r2 WHERE r2.name = r.name) ORDER BY name LIMIT ?1"
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![limit], revision_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn get_active_skill(&self, name: &str) -> Result<Option<SkillRevisionRow>> {
        let name = name.to_string();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {REVISION_COLUMNS} FROM skill_revisions WHERE name = ?1 ORDER BY revision DESC LIMIT 1"
                );
                connection
                    .query_row(&sql, params![name], revision_from_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn list_skill_revisions(
        &self,
        name: &str,
        limit: usize,
    ) -> Result<Vec<SkillRevisionRow>> {
        let name = name.to_string();
        let limit = limit.clamp(1, MAX_LIST_LIMIT) as i64;
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {REVISION_COLUMNS} FROM skill_revisions WHERE name = ?1 ORDER BY revision DESC LIMIT ?2"
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![name, limit], revision_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn list_skill_proposals(
        &self,
        name: Option<&str>,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SkillProposalRow>> {
        let name = name.map(str::to_string);
        let state = state.map(str::to_string);
        if state.as_deref().is_some_and(|state| {
            !matches!(state, "pending" | "approved" | "rejected" | "superseded")
        }) {
            return Err(PhoenixError::Invalid("unknown skill proposal state".into()));
        }
        let limit = limit.clamp(1, MAX_LIST_LIMIT) as i64;
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let sql = format!(
                    "SELECT {PROPOSAL_COLUMNS} FROM skill_proposals WHERE (?1 IS NULL OR name = ?1) AND (?2 IS NULL OR state = ?2) ORDER BY created_at DESC, id DESC LIMIT ?3"
                );
                let mut statement = connection
                    .prepare(&sql)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = statement
                    .query_map(params![name, state, limit], proposal_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_skill_proposal(
        &self,
        name: &str,
        base_revision: i64,
        description: &str,
        instructions: &str,
        rationale: &str,
        evidence: Option<&str>,
        proposer: &str,
    ) -> Result<SkillProposalRow> {
        validate_name(name)?;
        validate_text(description, "description", MAX_DESCRIPTION_BYTES, false)?;
        validate_text(instructions, "instructions", MAX_INSTRUCTIONS_BYTES, false)?;
        validate_text(rationale, "rationale", MAX_RATIONALE_BYTES, false)?;
        if let Some(evidence) = evidence {
            validate_text(evidence, "evidence", MAX_EVIDENCE_BYTES, true)?;
        }
        validate_text(proposer, "proposer", MAX_PROPOSER_BYTES, false)?;
        if base_revision < 0 {
            return Err(PhoenixError::Invalid(
                "base revision cannot be negative".into(),
            ));
        }
        let name = name.to_string();
        let description = description.trim().to_string();
        let instructions = instructions.trim().to_string();
        let rationale = rationale.trim().to_string();
        let evidence = evidence.map(str::to_string);
        let proposer = proposer.trim().to_string();
        let id = EventId::new().to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let current: i64 = tx
                    .query_row(
                        "SELECT COALESCE(MAX(revision), 0) FROM skill_revisions WHERE name = ?1",
                        params![name],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if current != base_revision {
                    return Err(PhoenixError::PermissionDenied(
                        "skill changed before this proposal was submitted".into(),
                    ));
                }
                let pending: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM skill_proposals WHERE name = ?1 AND state = 'pending'",
                        params![name],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                if pending >= 32 {
                    return Err(PhoenixError::Invalid(
                        "skill already has the maximum number of pending proposals".into(),
                    ));
                }
                tx.execute(
                    "INSERT INTO skill_proposals(id, name, base_revision, description, instructions, rationale, evidence, proposer, state, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', ?9)",
                    params![id, name, base_revision, description, instructions, rationale, evidence, proposer, now],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let sql = format!("SELECT {PROPOSAL_COLUMNS} FROM skill_proposals WHERE id = ?1");
                let row = tx
                    .query_row(&sql, params![id], proposal_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn review_skill_proposal(
        &self,
        proposal_id: &str,
        approve: bool,
        reviewer: &str,
        review_note: Option<&str>,
    ) -> Result<SkillProposalRow> {
        validate_text(reviewer, "reviewer", MAX_PROPOSER_BYTES, false)?;
        if let Some(note) = review_note {
            validate_text(note, "review note", MAX_REVIEW_NOTE_BYTES, true)?;
        }
        let id = proposal_id.to_string();
        let reviewer = reviewer.trim().to_string();
        let review_note = review_note.map(str::to_string);
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let sql = format!("SELECT {PROPOSAL_COLUMNS} FROM skill_proposals WHERE id = ?1");
                let proposal = tx
                    .query_row(&sql, params![id], proposal_from_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "skill proposal",
                        id: id.clone(),
                    })?;
                if proposal.state != "pending" {
                    tx.commit()
                        .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                    return Ok(proposal);
                }
                let current: i64 = tx
                    .query_row(
                        "SELECT COALESCE(MAX(revision), 0) FROM skill_revisions WHERE name = ?1",
                        params![proposal.name],
                        |row| row.get(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let state = if current != proposal.base_revision {
                    "superseded"
                } else if approve {
                    "approved"
                } else {
                    "rejected"
                };
                if state == "approved" {
                    let revision = current + 1;
                    tx.execute(
                        "INSERT INTO skill_revisions(name, revision, description, instructions, source, author, note, created_at) VALUES (?1, ?2, ?3, ?4, 'approved_proposal', ?5, ?6, ?7)",
                        params![proposal.name, revision, proposal.description, proposal.instructions, reviewer, format!("proposal {}: {}", proposal.id, proposal.rationale), now],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                }
                tx.execute(
                    "UPDATE skill_proposals SET state = ?1, reviewer = ?2, review_note = ?3, reviewed_at = ?4 WHERE id = ?5 AND state = 'pending'",
                    params![state, reviewer, review_note, now, proposal.id],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let row = tx
                    .query_row(&sql, params![proposal.id], proposal_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    pub async fn rollback_skill(
        &self,
        name: &str,
        target_revision: i64,
        actor: &str,
        reason: &str,
    ) -> Result<SkillRevisionRow> {
        validate_name(name)?;
        validate_text(actor, "actor", MAX_PROPOSER_BYTES, false)?;
        validate_text(reason, "reason", MAX_REVIEW_NOTE_BYTES, false)?;
        if target_revision < 1 {
            return Err(PhoenixError::Invalid(
                "target revision must be positive".into(),
            ));
        }
        let name = name.to_string();
        let actor = actor.trim().to_string();
        let reason = reason.trim().to_string();
        let now = Utc::now().to_rfc3339();
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|connection| {
                let tx = connection
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let sql = format!(
                    "SELECT {REVISION_COLUMNS} FROM skill_revisions WHERE name = ?1 AND revision = ?2"
                );
                let target = tx
                    .query_row(&sql, params![name, target_revision], revision_from_row)
                    .optional()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "skill revision",
                        id: format!("{name}@{target_revision}"),
                    })?;
                let revision = tx
                    .query_row(
                        "SELECT COALESCE(MAX(revision), 0) + 1 FROM skill_revisions WHERE name = ?1",
                        params![name],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.execute(
                    "INSERT INTO skill_revisions(name, revision, description, instructions, source, author, note, created_at) VALUES (?1, ?2, ?3, ?4, 'rollback', ?5, ?6, ?7)",
                    params![name, revision, target.description, target.instructions, actor, format!("Restored revision {target_revision}: {reason}"), now],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let revision_sql = format!("SELECT {REVISION_COLUMNS} FROM skill_revisions WHERE name = ?1 AND revision = ?2");
                let row = tx
                    .query_row(&revision_sql, params![name, revision], revision_from_row)
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                tx.commit()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(row)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    async fn store() -> (Store, TempDir) {
        let dir = TempDir::new().unwrap();
        let store = Store::new(&dir.path().join("skills.db")).unwrap();
        (store, dir)
    }

    #[tokio::test]
    async fn skill_proposal_requires_review_and_rollback_appends_a_revision() {
        let (store, _dir) = store().await;
        let pending = store
            .create_skill_proposal(
                "rust-review",
                0,
                "Review Rust changes",
                "Check ownership and error paths.",
                "Found repeated missed error branches.",
                Some("Run 12 showed the issue."),
                "bot_1",
            )
            .await
            .unwrap();
        assert_eq!(pending.state, "pending");
        assert!(store
            .get_active_skill("rust-review")
            .await
            .unwrap()
            .is_none());

        let approved = store
            .review_skill_proposal(&pending.id, true, "operator", Some("Looks good"))
            .await
            .unwrap();
        assert_eq!(approved.state, "approved");
        let active = store
            .get_active_skill("rust-review")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.revision, 1);
        assert_eq!(active.instructions, "Check ownership and error paths.");

        let next = store
            .create_skill_proposal(
                "rust-review",
                1,
                "Review Rust changes",
                "Check ownership, error paths, and tests.",
                "Added test coverage guidance.",
                None,
                "bot_1",
            )
            .await
            .unwrap();
        store
            .review_skill_proposal(&next.id, true, "operator", None)
            .await
            .unwrap();
        let restored = store
            .rollback_skill(
                "rust-review",
                1,
                "operator",
                "The new guidance was too broad",
            )
            .await
            .unwrap();
        assert_eq!(restored.revision, 3);
        assert_eq!(restored.instructions, "Check ownership and error paths.");
        assert_eq!(
            store
                .list_skill_revisions("rust-review", 10)
                .await
                .unwrap()
                .len(),
            3
        );
    }

    #[tokio::test]
    async fn stale_skill_proposal_is_superseded_instead_of_activated() {
        let (store, _dir) = store().await;
        let first = store
            .create_skill_proposal("safe-name", 0, "First", "First body", "Reason", None, "bot")
            .await
            .unwrap();
        let concurrent = store
            .create_skill_proposal(
                "safe-name",
                0,
                "Second",
                "Second body",
                "Reason",
                None,
                "bot",
            )
            .await
            .unwrap();
        store
            .review_skill_proposal(&first.id, true, "operator", None)
            .await
            .unwrap();
        let result = store
            .review_skill_proposal(&concurrent.id, true, "operator", None)
            .await
            .unwrap();
        assert_eq!(result.state, "superseded");
        assert_eq!(
            store
                .get_active_skill("safe-name")
                .await
                .unwrap()
                .unwrap()
                .instructions,
            "First body"
        );
    }

    #[tokio::test]
    async fn skill_proposals_validate_names_and_lengths() {
        let (store, _dir) = store().await;
        assert!(store
            .create_skill_proposal("../escape", 0, "Description", "Body", "Reason", None, "bot")
            .await
            .is_err());
        assert!(store
            .create_skill_proposal("valid", 0, "", "Body", "Reason", None, "bot")
            .await
            .is_err());
    }
}
