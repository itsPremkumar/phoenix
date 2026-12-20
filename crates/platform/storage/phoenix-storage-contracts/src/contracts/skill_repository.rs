use crate::skills::{
    SkillCuratorRow, SkillGraphRow, SkillProposalRow, SkillRevisionRow, SkillRow, SkillTier,
    SkillTierRow, SkillUsageRow,
};
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait SkillRepository: Send + Sync {
    /// `limit` is clamped by the implementation; `offset` skips that many rows.
    async fn list_skills(&self, limit: usize, offset: usize) -> Result<Vec<SkillRow>>;
    async fn get_skill(&self, name: &str) -> Result<Option<SkillRow>>;
    async fn register_skill(&self, name: &str, description: &str, path: Option<&str>)
        -> Result<()>;
    async fn update_skill_description(&self, name: &str, description: &str) -> Result<bool>;
    async fn remove_skill(&self, name: &str) -> Result<bool>;
    /// Deletes a skill and the rows that hang off it (tier, revisions, pins,
    /// usage and graph edges). This is the destructive delete; use
    /// [`Self::remove_skill`] to only disable a skill.
    async fn purge_skill(&self, name: &str) -> Result<bool>;
    async fn get_skill_tier(&self, skill_name: &str) -> Result<Option<SkillTierRow>>;
    async fn set_skill_tier(
        &self,
        skill_name: &str,
        tier: SkillTier,
        reason: Option<&str>,
    ) -> Result<()>;
    async fn list_skill_tiers(&self, limit: usize, offset: usize) -> Result<Vec<SkillTierRow>>;
    /// Tiers filtered by tier in SQL: a caller must never post-filter a capped
    /// page, which would silently omit matching rows beyond the page.
    async fn list_skill_tiers_by_tier(
        &self,
        tier: SkillTier,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<SkillTierRow>>;
    async fn insert_skill_proposal(&self, proposal: &SkillProposalRow) -> Result<()>;
    async fn list_skill_proposals(
        &self,
        skill_name: Option<&str>,
        state: Option<&str>,
    ) -> Result<Vec<SkillProposalRow>>;
    async fn get_skill_proposal(&self, id: &str) -> Result<Option<SkillProposalRow>>;
    async fn review_skill_proposal(
        &self,
        id: &str,
        state: &str,
        reviewed_by: &str,
        note: Option<&str>,
    ) -> Result<bool>;
    async fn record_skill_use(&self, skill_name: &str) -> Result<()>;
    async fn get_skill_usage(&self, skill_name: &str) -> Result<Option<SkillUsageRow>>;
    async fn list_skill_usage(&self, limit: usize, offset: usize) -> Result<Vec<SkillUsageRow>>;
    async fn pin_skill(&self, skill_name: &str) -> Result<()>;
    async fn unpin_skill(&self, skill_name: &str) -> Result<bool>;
    async fn list_pinned_skills(&self, limit: usize, offset: usize) -> Result<Vec<String>>;
    /// Point read for the pin join: a capped pin page can omit a pinned name.
    async fn is_skill_pinned(&self, skill_name: &str) -> Result<bool>;
    async fn insert_skill_revision(&self, revision: &SkillRevisionRow) -> Result<()>;
    async fn list_skill_revisions(&self, skill_name: &str) -> Result<Vec<SkillRevisionRow>>;
    async fn next_skill_version(&self, skill_name: &str) -> Result<i64>;
    async fn insert_skill_graph_edge(
        &self,
        from_skill: &str,
        to_skill: &str,
        relation: &str,
    ) -> Result<()>;
    async fn list_skill_graph(&self) -> Result<Vec<SkillGraphRow>>;
    async fn insert_skill_curator_log(&self, row: &SkillCuratorRow) -> Result<()>;
    async fn list_skill_curator_log(&self, limit: usize) -> Result<Vec<SkillCuratorRow>>;
}
