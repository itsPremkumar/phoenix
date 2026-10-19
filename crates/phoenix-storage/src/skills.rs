//! Skill curation: tiers, proposals, usage, pins, revisions and the skill graph.
//!
//! The installed-skill record lives in the `skills` table; this module owns how a skill is
//! *curated*: the tier it occupies, the proposals that would change it, and the evidence that
//! it earns its place.

use phoenix_core::{PhoenixError, Result};
use rusqlite::{params, OptionalExtension, Row};

use crate::store::Store;

/// The tier a skill occupies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SkillTier {
    /// Seen, but not yet evaluated.
    Observed,
    /// Under evaluation.
    Candidate,
    /// May be loaded by the agent.
    Loadable,
    /// A skill that has proven itself.
    Graduated,
    /// Hidden from discovery without being uninstalled.
    Quarantined,
}

impl SkillTier {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillTier::Observed => "observed",
            SkillTier::Candidate => "candidate",
            SkillTier::Loadable => "loadable",
            SkillTier::Graduated => "graduated",
            SkillTier::Quarantined => "quarantined",
        }
    }

    /// Parse a tier name.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "observed" => Some(SkillTier::Observed),
            "candidate" => Some(SkillTier::Candidate),
            "loadable" => Some(SkillTier::Loadable),
            "graduated" => Some(SkillTier::Graduated),
            "quarantined" => Some(SkillTier::Quarantined),
            _ => None,
        }
    }

    /// Every tier.
    pub const ALL: &'static [SkillTier] = &[
        SkillTier::Observed,
        SkillTier::Candidate,
        SkillTier::Loadable,
        SkillTier::Graduated,
        SkillTier::Quarantined,
    ];
}

/// A tier record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillTierRow {
    pub skill_name: String,
    pub tier: String,
    pub reason: Option<String>,
    pub promoted_at: Option<String>,
    pub updated_at: String,
}

/// A proposal to change a skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillProposalRow {
    pub id: String,
    pub skill_name: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub rationale: String,
    pub evidence: String,
    /// `proposed`, `approved` or `rejected`.
    pub state: String,
    pub author: Option<String>,
    pub created_at: String,
    pub reviewed_at: Option<String>,
    pub reviewed_by: Option<String>,
    pub review_note: Option<String>,
}

/// A usage counter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillUsageRow {
    pub skill_name: String,
    pub count: i64,
    pub last_used_at: Option<String>,
    pub updated_at: String,
}

/// A skill revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRevisionRow {
    pub id: String,
    pub skill_name: String,
    pub version: i64,
    pub body: String,
    pub checksum: Option<String>,
    pub source: String,
    pub created_at: String,
}

/// A relation between two skills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillGraphRow {
    pub from_skill: String,
    pub to_skill: String,
    pub relation: String,
    pub created_at: String,
}

/// A curator action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillCuratorRow {
    pub id: String,
    pub action: String,
    pub skill_name: Option<String>,
    pub detail: String,
    pub created_at: String,
}

/// An installed skill record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRow {
    pub id: String,
    pub name: String,
    pub version: String,
    pub path: Option<String>,
    pub description: Option<String>,
    pub manifest: String,
    pub enabled: bool,
    pub installed_at: String,
    pub checksum: Option<String>,
}

impl Store {
    /// List the installed skills.
    pub async fn list_skills(&self) -> Result<Vec<SkillRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, name, version, path, description, manifest, enabled,
                                installed_at, checksum
                         FROM skills ORDER BY name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(SkillRow {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            version: row.get(2)?,
                            path: row.get(3)?,
                            description: row.get(4)?,
                            manifest: row.get(5)?,
                            enabled: row.get::<_, i64>(6)? != 0,
                            installed_at: row.get(7)?,
                            checksum: row.get(8)?,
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

    /// Record a skill as installed, or refresh its description and path.
    pub async fn register_skill(
        &self,
        name: &str,
        description: &str,
        path: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let name = name.to_string();
        let description = description.to_string();
        let path = path.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let id = format!("skl_{}", phoenix_core::MemoryId::new().simple());
                conn.execute(
                    "INSERT INTO skills(id, name, version, path, description, manifest, enabled,
                                       installed_at)
                     VALUES (?1, ?2, '1', ?3, ?4, '{}', 1, datetime('now'))
                     ON CONFLICT(name) DO UPDATE SET
                        description = excluded.description, path = excluded.path",
                    params![id, name, path, description],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Update a skill's description.
    pub async fn update_skill_description(&self, name: &str, description: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let name = name.to_string();
        let description = description.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE skills SET description = ?2 WHERE name = ?1",
                        params![name, description],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Remove an installed skill.
    pub async fn remove_skill(&self, name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let name = name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute("DELETE FROM skills WHERE name = ?1", params![name])
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Read a skill's tier.
    pub async fn get_skill_tier(&self, skill_name: &str) -> Result<Option<SkillTierRow>> {
        let pool = self.pool.clone();
        let skill_name = skill_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT skill_name, tier, reason, promoted_at, updated_at
                     FROM skill_tiers WHERE skill_name = ?1",
                    params![skill_name],
                    |row| {
                        Ok(SkillTierRow {
                            skill_name: row.get(0)?,
                            tier: row.get(1)?,
                            reason: row.get(2)?,
                            promoted_at: row.get(3)?,
                            updated_at: row.get(4)?,
                        })
                    },
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Place a skill in a tier.
    pub async fn set_skill_tier(
        &self,
        skill_name: &str,
        tier: SkillTier,
        reason: Option<&str>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let skill_name = skill_name.to_string();
        let tier = tier.as_str().to_string();
        let reason = reason.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO skill_tiers(skill_name, tier, reason, promoted_at, updated_at)
                     VALUES (?1, ?2, ?3, datetime('now'), datetime('now'))
                     ON CONFLICT(skill_name) DO UPDATE SET
                        tier = excluded.tier, reason = excluded.reason,
                        promoted_at = datetime('now'), updated_at = datetime('now')",
                    params![skill_name, tier, reason],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List every skill's tier.
    pub async fn list_skill_tiers(&self) -> Result<Vec<SkillTierRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT skill_name, tier, reason, promoted_at, updated_at
                         FROM skill_tiers ORDER BY skill_name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(SkillTierRow {
                            skill_name: row.get(0)?,
                            tier: row.get(1)?,
                            reason: row.get(2)?,
                            promoted_at: row.get(3)?,
                            updated_at: row.get(4)?,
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

    /// Insert a proposal.
    pub async fn insert_skill_proposal(&self, proposal: &SkillProposalRow) -> Result<()> {
        let pool = self.pool.clone();
        let proposal = proposal.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO skill_proposals(id, skill_name, kind, title, body, rationale,
                                                evidence, state, author, created_at, reviewed_at,
                                                reviewed_by, review_note)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![
                        proposal.id,
                        proposal.skill_name,
                        proposal.kind,
                        proposal.title,
                        proposal.body,
                        proposal.rationale,
                        proposal.evidence,
                        proposal.state,
                        proposal.author,
                        proposal.created_at,
                        proposal.reviewed_at,
                        proposal.reviewed_by,
                        proposal.review_note
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List proposals, optionally for one skill.
    pub async fn list_skill_proposals(
        &self,
        skill_name: Option<&str>,
        state: Option<&str>,
    ) -> Result<Vec<SkillProposalRow>> {
        let pool = self.pool.clone();
        let skill_name = skill_name.map(str::to_string);
        let state = state.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, skill_name, kind, title, body, rationale, evidence, state,
                                author, created_at, reviewed_at, reviewed_by, review_note
                         FROM skill_proposals
                         WHERE (?1 IS NULL OR skill_name = ?1) AND (?2 IS NULL OR state = ?2)
                         ORDER BY created_at DESC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![skill_name, state], |row| {
                        Ok(SkillProposalRow {
                            id: row.get(0)?,
                            skill_name: row.get(1)?,
                            kind: row.get(2)?,
                            title: row.get(3)?,
                            body: row.get(4)?,
                            rationale: row.get(5)?,
                            evidence: row.get(6)?,
                            state: row.get(7)?,
                            author: row.get(8)?,
                            created_at: row.get(9)?,
                            reviewed_at: row.get(10)?,
                            reviewed_by: row.get(11)?,
                            review_note: row.get(12)?,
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

    /// Read a proposal.
    pub async fn get_skill_proposal(&self, id: &str) -> Result<Option<SkillProposalRow>> {
        let pool = self.pool.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.query_row(
                    "SELECT id, skill_name, kind, title, body, rationale, evidence, state, author,
                            created_at, reviewed_at, reviewed_by, review_note
                     FROM skill_proposals WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok(SkillProposalRow {
                            id: row.get(0)?,
                            skill_name: row.get(1)?,
                            kind: row.get(2)?,
                            title: row.get(3)?,
                            body: row.get(4)?,
                            rationale: row.get(5)?,
                            evidence: row.get(6)?,
                            state: row.get(7)?,
                            author: row.get(8)?,
                            created_at: row.get(9)?,
                            reviewed_at: row.get(10)?,
                            reviewed_by: row.get(11)?,
                            review_note: row.get(12)?,
                        })
                    },
                )
                .optional()
                .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Review a proposal.
    ///
    /// A proposal may be reviewed from `proposed` or from `evaluated`: the workshop evaluates a
    /// proposal first and promotes it afterwards, so both states are reviewable.
    pub async fn review_skill_proposal(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> Result<bool> {
        let pool = self.pool.clone();
        let id = id.to_string();
        let state = state.to_string();
        let reviewed_by = reviewed_by.to_string();
        let note = note.map(str::to_string);
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "UPDATE skill_proposals SET state = ?2, reviewed_by = ?3, review_note = ?4,
                                                 reviewed_at = datetime('now')
                         WHERE id = ?1 AND state IN ('proposed', 'evaluated')",
                        params![id, state, reviewed_by, note],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a skill use.
    pub async fn record_skill_use(&self, skill_name: &str) -> Result<()> {
        let pool = self.pool.clone();
        let skill_name = skill_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO skill_usage(skill_name, count, last_used_at, updated_at)
                     VALUES (?1, 1, datetime('now'), datetime('now'))
                     ON CONFLICT(skill_name) DO UPDATE SET
                        count = skill_usage.count + 1,
                        last_used_at = datetime('now'),
                        updated_at = datetime('now')",
                    params![skill_name],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the usage counters.
    pub async fn list_skill_usage(&self) -> Result<Vec<SkillUsageRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT skill_name, count, last_used_at, updated_at
                         FROM skill_usage ORDER BY count DESC, skill_name ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(SkillUsageRow {
                            skill_name: row.get(0)?,
                            count: row.get(1)?,
                            last_used_at: row.get(2)?,
                            updated_at: row.get(3)?,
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

    /// Pin a skill.
    pub async fn pin_skill(&self, skill_name: &str) -> Result<()> {
        let pool = self.pool.clone();
        let skill_name = skill_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO skill_pins(skill_name) VALUES (?1)
                     ON CONFLICT(skill_name) DO NOTHING",
                    params![skill_name],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Unpin a skill.
    pub async fn unpin_skill(&self, skill_name: &str) -> Result<bool> {
        let pool = self.pool.clone();
        let skill_name = skill_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let changed = conn
                    .execute(
                        "DELETE FROM skill_pins WHERE skill_name = ?1",
                        params![skill_name],
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(changed > 0)
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the pinned skills.
    pub async fn list_pinned_skills(&self) -> Result<Vec<String>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare("SELECT skill_name FROM skill_pins ORDER BY pinned_at DESC")
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|error| PhoenixError::Storage(error.to_string()))
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// Record a skill revision.
    pub async fn insert_skill_revision(&self, revision: &SkillRevisionRow) -> Result<()> {
        let pool = self.pool.clone();
        let revision = revision.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO skill_revisions(id, skill_name, version, body, checksum, source,
                                                 created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        revision.id,
                        revision.skill_name,
                        revision.version,
                        revision.body,
                        revision.checksum,
                        revision.source,
                        revision.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List a skill's revisions, newest first.
    pub async fn list_skill_revisions(&self, skill_name: &str) -> Result<Vec<SkillRevisionRow>> {
        let pool = self.pool.clone();
        let skill_name = skill_name.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, skill_name, version, body, checksum, source, created_at
                         FROM skill_revisions WHERE skill_name = ?1 ORDER BY version DESC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![skill_name], |row| {
                        Ok(SkillRevisionRow {
                            id: row.get(0)?,
                            skill_name: row.get(1)?,
                            version: row.get(2)?,
                            body: row.get(3)?,
                            checksum: row.get(4)?,
                            source: row.get(5)?,
                            created_at: row.get(6)?,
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

    /// The next revision number for a skill.
    pub async fn next_skill_version(&self, skill_name: &str) -> Result<i64> {
        let revisions = self.list_skill_revisions(skill_name).await?;
        Ok(revisions.first().map(|row| row.version + 1).unwrap_or(1))
    }

    /// Link two skills.
    pub async fn insert_skill_graph_edge(
        &self,
        from_skill: &str,
        to_skill: &str,
        relation: &str,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let from_skill = from_skill.to_string();
        let to_skill = to_skill.to_string();
        let relation = relation.to_string();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO skill_graph(from_skill, to_skill, relation, created_at)
                     VALUES (?1, ?2, ?3, datetime('now'))
                     ON CONFLICT(from_skill, to_skill, relation) DO NOTHING",
                    params![from_skill, to_skill, relation],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the skill graph.
    pub async fn list_skill_graph(&self) -> Result<Vec<SkillGraphRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT from_skill, to_skill, relation, created_at
                         FROM skill_graph ORDER BY from_skill ASC, relation ASC",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(SkillGraphRow {
                            from_skill: row.get(0)?,
                            to_skill: row.get(1)?,
                            relation: row.get(2)?,
                            created_at: row.get(3)?,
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

    /// Record a curator action.
    pub async fn insert_skill_curator_log(&self, row: &SkillCuratorRow) -> Result<()> {
        let pool = self.pool.clone();
        let row = row.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                conn.execute(
                    "INSERT INTO skill_curator_log(id, action, skill_name, detail, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        row.id,
                        row.action,
                        row.skill_name,
                        row.detail,
                        row.created_at
                    ],
                )
                .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                Ok(())
            })
        })
        .await
        .map_err(|error| PhoenixError::Internal(error.to_string()))?
    }

    /// List the curator journal.
    pub async fn list_skill_curator_log(&self, limit: usize) -> Result<Vec<SkillCuratorRow>> {
        let pool = self.pool.clone();
        tokio::task::spawn_blocking(move || {
            pool.with_conn(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT id, action, skill_name, detail, created_at
                         FROM skill_curator_log ORDER BY created_at DESC LIMIT ?1",
                    )
                    .map_err(|error| PhoenixError::Storage(error.to_string()))?;
                let rows = stmt
                    .query_map(params![limit as i64], |row| {
                        Ok(SkillCuratorRow {
                            id: row.get(0)?,
                            action: row.get(1)?,
                            skill_name: row.get(2)?,
                            detail: row.get(3)?,
                            created_at: row.get(4)?,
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
}
