use super::common::storage_error;
use crate::{
    skills::{
        SkillCuratorRow, SkillGraphRow, SkillProposalRow, SkillRevisionRow, SkillRow, SkillTier,
        SkillTierRow, SkillUsageRow,
    },
    SkillRepository,
};
use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use sha2::{Digest, Sha256};
use surrealdb::types::{RecordId, SurrealValue};

use crate::{
    engine::{optional, value},
    SurrealEngine,
};

/// The usage upsert keys the row with `type::record`, never `skill_usage:$name`:
/// SurrealDB does not accept a parameter as a record-id key.
const RECORD_SKILL_USE_STATEMENT: &str = "UPSERT type::record(\"skill_usage\", $name) \
     SET skill_name = $name, count = (count ?? 0) + 1, last_used_at = $now, \
     updated_at = $now RETURN AFTER;";

#[derive(Debug, Clone, SurrealValue)]
struct SkillRecord {
    record_id: String,
    name: String,
    version: String,
    path: Option<String>,
    description: Option<String>,
    manifest: String,
    enabled: bool,
    installed_at: String,
    checksum: Option<String>,
}
#[derive(Debug, Clone, SurrealValue)]
struct TierRecord {
    skill_name: String,
    tier: String,
    reason: Option<String>,
    promoted_at: Option<String>,
    updated_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct ProposalRecord {
    record_id: String,
    skill_name: String,
    kind: String,
    title: String,
    body: String,
    rationale: String,
    evidence: String,
    state: String,
    author: Option<String>,
    created_at: String,
    reviewed_at: Option<String>,
    reviewed_by: Option<String>,
    review_note: Option<String>,
}
#[derive(Debug, Clone, SurrealValue)]
struct UsageRecord {
    skill_name: String,
    count: i64,
    last_used_at: Option<String>,
    updated_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct PinRecord {
    skill_name: String,
    pinned_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct RevisionRecord {
    record_id: String,
    skill_name: String,
    version: i64,
    body: String,
    checksum: Option<String>,
    source: String,
    created_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct GraphRecord {
    from_skill: String,
    to_skill: String,
    relation: String,
    created_at: String,
}
#[derive(Debug, Clone, SurrealValue)]
struct CuratorRecord {
    record_id: String,
    action: String,
    skill_name: Option<String>,
    detail: String,
    created_at: String,
}

#[derive(Clone)]
pub struct SurrealSkillRepository {
    engine: SurrealEngine,
}

// Every list statement carries the page bound into SQL, so a list endpoint
// costs the requested page instead of the whole table. Ordering is total
// (a unique column ends each ORDER BY) so offset pages never overlap.
const LIST_SKILLS_STATEMENT: &str =
    "SELECT * FROM skill ORDER BY name ASC LIMIT $limit START $offset;";
const LIST_SKILL_TIERS_STATEMENT: &str =
    "SELECT * FROM skill_tier ORDER BY skill_name ASC LIMIT $limit START $offset;";
const LIST_SKILL_TIERS_BY_TIER_STATEMENT: &str =
    "SELECT * FROM skill_tier WHERE tier = $tier ORDER BY skill_name ASC LIMIT $limit START $offset;";
const LIST_SKILL_USAGE_STATEMENT: &str =
    "SELECT * FROM skill_usage ORDER BY count DESC, skill_name ASC LIMIT $limit START $offset;";
const LIST_PINNED_SKILLS_STATEMENT: &str =
    "SELECT * FROM skill_pin ORDER BY pinned_at DESC, skill_name ASC LIMIT $limit START $offset;";

impl SurrealSkillRepository {
    pub fn new(engine: SurrealEngine) -> Self {
        Self { engine }
    }
    fn skill(row: SkillRecord) -> SkillRow {
        SkillRow {
            id: row.record_id,
            name: row.name,
            version: row.version,
            path: row.path,
            description: row.description,
            manifest: row.manifest,
            enabled: row.enabled,
            installed_at: row.installed_at,
            checksum: row.checksum,
        }
    }
    fn tier(row: TierRecord) -> SkillTierRow {
        SkillTierRow {
            skill_name: row.skill_name,
            tier: row.tier,
            reason: row.reason,
            promoted_at: row.promoted_at,
            updated_at: row.updated_at,
        }
    }
    fn proposal(row: ProposalRecord) -> SkillProposalRow {
        SkillProposalRow {
            id: row.record_id,
            skill_name: row.skill_name,
            kind: row.kind,
            title: row.title,
            body: row.body,
            rationale: row.rationale,
            evidence: row.evidence,
            state: row.state,
            author: row.author,
            created_at: row.created_at,
            reviewed_at: row.reviewed_at,
            reviewed_by: row.reviewed_by,
            review_note: row.review_note,
        }
    }
    fn usage(row: UsageRecord) -> SkillUsageRow {
        SkillUsageRow {
            skill_name: row.skill_name,
            count: row.count,
            last_used_at: row.last_used_at,
            updated_at: row.updated_at,
        }
    }
    fn revision(row: RevisionRecord) -> SkillRevisionRow {
        SkillRevisionRow {
            id: row.record_id,
            skill_name: row.skill_name,
            version: row.version,
            body: row.body,
            checksum: row.checksum,
            source: row.source,
            created_at: row.created_at,
        }
    }
    fn graph(row: GraphRecord) -> SkillGraphRow {
        SkillGraphRow {
            from_skill: row.from_skill,
            to_skill: row.to_skill,
            relation: row.relation,
            created_at: row.created_at,
        }
    }
    fn curator(row: CuratorRecord) -> SkillCuratorRow {
        SkillCuratorRow {
            id: row.record_id,
            action: row.action,
            skill_name: row.skill_name,
            detail: row.detail,
            created_at: row.created_at,
        }
    }
}

#[async_trait]
impl SkillRepository for SurrealSkillRepository {
    async fn list_skills(&self, limit: usize, offset: usize) -> Result<Vec<SkillRow>> {
        let (limit, offset) = crate::page_bounds(limit, offset);
        let rows: Vec<SkillRecord> = self
            .engine
            .query_with(
                LIST_SKILLS_STATEMENT,
                vec![("limit", value(limit)), ("offset", value(offset))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::skill).collect())
    }
    async fn get_skill(&self, name: &str) -> Result<Option<SkillRow>> {
        let rows: Vec<SkillRecord> = self
            .engine
            .query_with(
                "SELECT * FROM skill WHERE name = $name LIMIT 1;",
                vec![("name", value(name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Self::skill))
    }
    async fn register_skill(
        &self,
        name: &str,
        description: &str,
        path: Option<&str>,
    ) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(PhoenixError::Invalid("a skill needs a name".into()));
        }
        let existing: Vec<SkillRecord> = self
            .engine
            .query_with(
                "SELECT * FROM skill WHERE name = $name LIMIT 1;",
                vec![("name", value(name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        let row = existing
            .into_iter()
            .next()
            .map(|old| SkillRecord {
                path: path.map(str::to_owned),
                description: Some(description.to_owned()),
                ..old
            })
            .unwrap_or_else(|| SkillRecord {
                record_id: format!("skl_{}", phoenix_core::MemoryId::new().simple()),
                name: name.to_owned(),
                version: "1".into(),
                path: path.map(str::to_owned),
                description: Some(description.to_owned()),
                manifest: "{}".into(),
                enabled: true,
                installed_at: chrono::Utc::now().to_rfc3339(),
                checksum: None,
            });
        let _: Option<SkillRecord> = self
            .engine
            .db()
            .upsert(RecordId::new("skill", name))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn update_skill_description(&self, name: &str, description: &str) -> Result<bool> {
        let rows: Vec<SkillRecord> = self
            .engine
            .query_with(
                "UPDATE skill SET description = $description WHERE name = $name RETURN AFTER;",
                vec![
                    ("description", optional(Some(description.to_owned()))),
                    ("name", value(name.to_owned())),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn remove_skill(&self, name: &str) -> Result<bool> {
        let rows: Vec<SkillRecord> = self
            .engine
            .query_with(
                "DELETE skill WHERE name = $name RETURN BEFORE;",
                vec![("name", value(name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn purge_skill(&self, name: &str) -> Result<bool> {
        // A skill row alone is not the skill: tiers, revisions (history and
        // exports), pins, usage and graph edges all reference it by name and
        // used to survive the delete. One transaction keeps them consistent.
        let rows: Vec<SkillRecord> = self
            .engine
            .query_with_at(
                "BEGIN TRANSACTION; \
                 DELETE skill WHERE name = $name RETURN BEFORE; \
                 DELETE skill_tier WHERE skill_name = $name; \
                 DELETE skill_revision WHERE skill_name = $name; \
                 DELETE skill_pin WHERE skill_name = $name; \
                 DELETE skill_usage WHERE skill_name = $name; \
                 DELETE skill_graph WHERE from_skill = $name OR to_skill = $name; \
                 COMMIT TRANSACTION;",
                vec![("name", value(name.to_owned()))],
                1,
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn get_skill_tier(&self, skill_name: &str) -> Result<Option<SkillTierRow>> {
        let rows: Vec<TierRecord> = self
            .engine
            .query_with(
                "SELECT * FROM skill_tier WHERE skill_name = $name LIMIT 1;",
                vec![("name", value(skill_name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Self::tier))
    }
    async fn set_skill_tier(
        &self,
        skill_name: &str,
        tier: SkillTier,
        reason: Option<&str>,
    ) -> Result<()> {
        let now = chrono::Utc::now().to_rfc3339();
        let row = TierRecord {
            skill_name: skill_name.to_owned(),
            tier: tier.as_str().into(),
            reason: reason.map(str::to_owned),
            promoted_at: Some(now.clone()),
            updated_at: now,
        };
        let _: Option<TierRecord> = self
            .engine
            .db()
            .upsert(RecordId::new("skill_tier", skill_name))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn list_skill_tiers(&self, limit: usize, offset: usize) -> Result<Vec<SkillTierRow>> {
        let (limit, offset) = crate::page_bounds(limit, offset);
        let rows: Vec<TierRecord> = self
            .engine
            .query_with(
                LIST_SKILL_TIERS_STATEMENT,
                vec![("limit", value(limit)), ("offset", value(offset))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::tier).collect())
    }
    async fn list_skill_tiers_by_tier(
        &self,
        tier: SkillTier,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<SkillTierRow>> {
        let (limit, offset) = crate::page_bounds(limit, offset);
        let rows: Vec<TierRecord> = self
            .engine
            .query_with(
                LIST_SKILL_TIERS_BY_TIER_STATEMENT,
                vec![
                    ("tier", value(tier.as_str().to_owned())),
                    ("limit", value(limit)),
                    ("offset", value(offset)),
                ],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::tier).collect())
    }
    async fn insert_skill_proposal(&self, proposal: &SkillProposalRow) -> Result<()> {
        let row = ProposalRecord {
            record_id: proposal.id.clone(),
            skill_name: proposal.skill_name.clone(),
            kind: proposal.kind.clone(),
            title: proposal.title.clone(),
            body: proposal.body.clone(),
            rationale: proposal.rationale.clone(),
            evidence: proposal.evidence.clone(),
            state: proposal.state.clone(),
            author: proposal.author.clone(),
            created_at: proposal.created_at.clone(),
            reviewed_at: proposal.reviewed_at.clone(),
            reviewed_by: proposal.reviewed_by.clone(),
            review_note: proposal.review_note.clone(),
        };
        let _: Option<ProposalRecord> = self
            .engine
            .db()
            .create(RecordId::new("skill_proposal", row.record_id.clone()))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn list_skill_proposals(
        &self,
        skill_name: Option<&str>,
        state: Option<&str>,
    ) -> Result<Vec<SkillProposalRow>> {
        let rows: Vec<ProposalRecord> = self.engine.query_with("SELECT * FROM skill_proposal WHERE ($skill = NONE OR skill_name = $skill) AND ($state = NONE OR state = $state) ORDER BY created_at DESC, record_id DESC;", vec![("skill", optional(skill_name.map(str::to_owned))), ("state", optional(state.map(str::to_owned)))]).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::proposal).collect())
    }
    async fn get_skill_proposal(&self, id: &str) -> Result<Option<SkillProposalRow>> {
        let rows: Vec<ProposalRecord> = self
            .engine
            .query_with(
                "SELECT * FROM skill_proposal WHERE record_id = $id LIMIT 1;",
                vec![("id", value(id.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Self::proposal))
    }
    async fn review_skill_proposal(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> Result<bool> {
        if !matches!(state, "approved" | "rejected" | "evaluated") {
            return Err(PhoenixError::Invalid(
                "proposal state must be approved, rejected or evaluated".into(),
            ));
        }
        let rows: Vec<ProposalRecord> = self.engine.query_with("UPDATE skill_proposal SET state = $state, reviewed_by = $reviewer, review_note = $note, reviewed_at = $now WHERE record_id = $id AND state IN ['proposed', 'evaluated'] RETURN AFTER;", vec![("state", value(state.to_owned())), ("reviewer", value(reviewed_by.to_owned())), ("note", optional(note.map(str::to_owned))), ("now", value(chrono::Utc::now().to_rfc3339())), ("id", value(id.to_owned()))]).await.map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn record_skill_use(&self, skill_name: &str) -> Result<()> {
        let now = chrono::Utc::now().to_rfc3339();
        let rows: Vec<UsageRecord> = self
            .engine
            .query_with(
                RECORD_SKILL_USE_STATEMENT,
                vec![("name", value(skill_name.to_owned())), ("now", value(now))],
            )
            .await
            .map_err(storage_error)?;
        if rows.is_empty() {
            return Err(PhoenixError::Storage(
                "SurrealDB did not return the updated skill usage row".into(),
            ));
        }
        Ok(())
    }
    async fn get_skill_usage(&self, skill_name: &str) -> Result<Option<SkillUsageRow>> {
        let rows: Vec<UsageRecord> = self
            .engine
            .query_with(
                "SELECT * FROM skill_usage WHERE skill_name = $name LIMIT 1;",
                vec![("name", value(skill_name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().next().map(Self::usage))
    }
    async fn list_skill_usage(&self, limit: usize, offset: usize) -> Result<Vec<SkillUsageRow>> {
        let (limit, offset) = crate::page_bounds(limit, offset);
        let rows: Vec<UsageRecord> = self
            .engine
            .query_with(
                LIST_SKILL_USAGE_STATEMENT,
                vec![("limit", value(limit)), ("offset", value(offset))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::usage).collect())
    }
    async fn pin_skill(&self, skill_name: &str) -> Result<()> {
        let existing: Vec<PinRecord> = self
            .engine
            .query_with(
                "SELECT * FROM skill_pin WHERE skill_name = $name LIMIT 1;",
                vec![("name", value(skill_name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        if !existing.is_empty() {
            return Ok(());
        }
        let row = PinRecord {
            skill_name: skill_name.to_owned(),
            pinned_at: chrono::Utc::now().to_rfc3339(),
        };
        let _: Option<PinRecord> = self
            .engine
            .db()
            .upsert(RecordId::new("skill_pin", skill_name))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn unpin_skill(&self, skill_name: &str) -> Result<bool> {
        let rows: Vec<PinRecord> = self
            .engine
            .query_with(
                "DELETE skill_pin WHERE skill_name = $name RETURN BEFORE;",
                vec![("name", value(skill_name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn list_pinned_skills(&self, limit: usize, offset: usize) -> Result<Vec<String>> {
        let (limit, offset) = crate::page_bounds(limit, offset);
        let rows: Vec<PinRecord> = self
            .engine
            .query_with(
                LIST_PINNED_SKILLS_STATEMENT,
                vec![("limit", value(limit)), ("offset", value(offset))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(|row| row.skill_name).collect())
    }
    async fn is_skill_pinned(&self, skill_name: &str) -> Result<bool> {
        let rows: Vec<PinRecord> = self
            .engine
            .query_with(
                "SELECT * FROM skill_pin WHERE skill_name = $name LIMIT 1;",
                vec![("name", value(skill_name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(!rows.is_empty())
    }
    async fn insert_skill_revision(&self, revision: &SkillRevisionRow) -> Result<()> {
        let row = RevisionRecord {
            record_id: revision.id.clone(),
            skill_name: revision.skill_name.clone(),
            version: revision.version,
            body: revision.body.clone(),
            checksum: revision.checksum.clone(),
            source: revision.source.clone(),
            created_at: revision.created_at.clone(),
        };
        let _: Option<RevisionRecord> = self
            .engine
            .db()
            .create(RecordId::new("skill_revision", row.record_id.clone()))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn list_skill_revisions(&self, skill_name: &str) -> Result<Vec<SkillRevisionRow>> {
        let rows: Vec<RevisionRecord> = self
            .engine
            .query_with(
                "SELECT * FROM skill_revision WHERE skill_name = $name ORDER BY version DESC;",
                vec![("name", value(skill_name.to_owned()))],
            )
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::revision).collect())
    }
    async fn next_skill_version(&self, skill_name: &str) -> Result<i64> {
        let rows: Vec<RevisionRecord> = self.engine.query_with("SELECT * FROM skill_revision WHERE skill_name = $name ORDER BY version DESC LIMIT 1;", vec![("name", value(skill_name.to_owned()))]).await.map_err(storage_error)?;
        Ok(rows.first().map(|row| row.version + 1).unwrap_or(1))
    }
    async fn insert_skill_graph_edge(
        &self,
        from_skill: &str,
        to_skill: &str,
        relation: &str,
    ) -> Result<()> {
        let existing: Vec<GraphRecord> = self.engine.query_with("SELECT * FROM skill_graph WHERE from_skill = $from AND to_skill = $to AND relation = $relation LIMIT 1;", vec![("from", value(from_skill.to_owned())), ("to", value(to_skill.to_owned())), ("relation", value(relation.to_owned()))]).await.map_err(storage_error)?;
        if !existing.is_empty() {
            return Ok(());
        }
        let row = GraphRecord {
            from_skill: from_skill.to_owned(),
            to_skill: to_skill.to_owned(),
            relation: relation.to_owned(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        let mut digest = Sha256::new();
        digest.update(from_skill.as_bytes());
        digest.update([0]);
        digest.update(to_skill.as_bytes());
        digest.update([0]);
        digest.update(relation.as_bytes());
        let id = hex::encode(digest.finalize());
        let _: Option<GraphRecord> = self
            .engine
            .db()
            .upsert(RecordId::new("skill_graph", id))
            .content(row)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn list_skill_graph(&self) -> Result<Vec<SkillGraphRow>> {
        let rows: Vec<GraphRecord> = self
            .engine
            .query("SELECT * FROM skill_graph ORDER BY from_skill ASC, relation ASC, to_skill ASC;")
            .await
            .map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::graph).collect())
    }
    async fn insert_skill_curator_log(&self, row: &SkillCuratorRow) -> Result<()> {
        let record = CuratorRecord {
            record_id: row.id.clone(),
            action: row.action.clone(),
            skill_name: row.skill_name.clone(),
            detail: row.detail.clone(),
            created_at: row.created_at.clone(),
        };
        let _: Option<CuratorRecord> = self
            .engine
            .db()
            .create(RecordId::new("skill_curator", record.record_id.clone()))
            .content(record)
            .await
            .map_err(|error| PhoenixError::Storage(error.to_string()))?;
        Ok(())
    }
    async fn list_skill_curator_log(&self, limit: usize) -> Result<Vec<SkillCuratorRow>> {
        let rows: Vec<CuratorRecord> = self.engine.query_with("SELECT * FROM skill_curator ORDER BY created_at DESC, record_id DESC LIMIT $limit;", vec![("limit", value(limit.clamp(1, 500) as i64))]).await.map_err(storage_error)?;
        Ok(rows.into_iter().map(Self::curator).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Task E2: the list endpoints must be bounded by the datastore, not by
    /// an in-memory truncation of a full table read. Four rows with a page of
    /// three must return three rows, and the second page the remaining one.
    #[tokio::test]
    async fn list_endpoints_bound_the_datastore_work_not_just_the_response() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealSkillRepository::new(engine.clone());
        for index in 0..4 {
            let name = format!("page-skill-{index}");
            repository
                .register_skill(&name, "seeded", None)
                .await
                .unwrap();
            repository
                .set_skill_tier(&name, SkillTier::Loadable, None)
                .await
                .unwrap();
            // `record_skill_use` keys the usage row with `type::record`, the
            // form SurrealDB accepts; seed through it rather than raw SQL.
            repository.record_skill_use(&name).await.unwrap();
            repository.pin_skill(&name).await.unwrap();
        }
        let limit = 3;
        assert_eq!(
            repository.list_skills(limit, 0).await.unwrap().len(),
            limit,
            "list_skills must carry the page bound into SQL"
        );
        assert_eq!(
            repository.list_skills(limit, limit).await.unwrap().len(),
            1,
            "the second page carries the offset into SQL"
        );
        assert_eq!(
            repository.list_skill_tiers(limit, 0).await.unwrap().len(),
            limit,
            "list_skill_tiers must carry the page bound into SQL"
        );
        assert_eq!(
            repository
                .list_skill_tiers_by_tier(SkillTier::Loadable, limit, 0)
                .await
                .unwrap()
                .len(),
            limit,
            "the tier filter is pushed into SQL, not applied after the page"
        );
        assert!(
            repository
                .list_skill_tiers_by_tier(SkillTier::Quarantined, limit, 0)
                .await
                .unwrap()
                .is_empty(),
            "a tier with no rows is never a post-filtered page"
        );
        assert!(
            repository.is_skill_pinned("page-skill-0").await.unwrap(),
            "the pin join is a point read"
        );
        assert!(!repository.is_skill_pinned("not-a-skill").await.unwrap());
        assert_eq!(
            repository.list_skill_usage(limit, 0).await.unwrap().len(),
            limit,
            "list_skill_usage must carry the page bound into SQL"
        );
        assert_eq!(
            repository.list_pinned_skills(limit, 0).await.unwrap().len(),
            limit,
            "list_pinned_skills must carry the page bound into SQL"
        );
        for statement in [
            LIST_SKILLS_STATEMENT,
            LIST_SKILL_TIERS_STATEMENT,
            LIST_SKILL_TIERS_BY_TIER_STATEMENT,
            LIST_SKILL_USAGE_STATEMENT,
            LIST_PINNED_SKILLS_STATEMENT,
        ] {
            assert!(
                statement.contains("LIMIT $limit START $offset"),
                "the list statement must bound the datastore work: {statement}"
            );
        }
    }

    /// The usage upsert keys the row with `type::record(...)`, the form
    /// SurrealDB accepts; a bare `$param` record-id key is rejected. Running
    /// the real statement proves the fixed shape, and the text assertion keeps
    /// the rejected one from coming back.
    #[tokio::test]
    async fn record_skill_use_upserts_through_a_typed_record_id() {
        let engine = SurrealEngine::open_isolated().await.unwrap();
        let repository = SurrealSkillRepository::new(engine);
        repository.record_skill_use("typed-skill").await.unwrap();
        repository.record_skill_use("typed-skill").await.unwrap();
        let usage = repository
            .get_skill_usage("typed-skill")
            .await
            .unwrap()
            .expect("the usage row round-trips");
        assert_eq!(usage.count, 2, "both uses increment the same row");
        assert!(
            RECORD_SKILL_USE_STATEMENT.contains("type::record(\"skill_usage\", $name)"),
            "{RECORD_SKILL_USE_STATEMENT}"
        );
        assert!(!RECORD_SKILL_USE_STATEMENT.contains("skill_usage:$name"));
    }
}
