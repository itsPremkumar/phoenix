//! Backend-neutral persistence contract for installed skills and their curation data.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::{
    skills::{
        SkillCuratorRow, SkillGraphRow, SkillProposalRow, SkillRevisionRow, SkillRow, SkillTier,
        SkillTierRow, SkillUsageRow,
    },
    Store,
};

#[async_trait]
pub trait SkillRepository: Send + Sync {
    async fn list_skills(&self) -> Result<Vec<SkillRow>>;
    async fn register_skill(&self, name: &str, description: &str, path: Option<&str>)
        -> Result<()>;
    async fn update_skill_description(&self, name: &str, description: &str) -> Result<bool>;
    async fn remove_skill(&self, name: &str) -> Result<bool>;
    async fn get_skill_tier(&self, skill_name: &str) -> Result<Option<SkillTierRow>>;
    async fn set_skill_tier(
        &self,
        skill_name: &str,
        tier: SkillTier,
        reason: Option<&str>,
    ) -> Result<()>;
    async fn list_skill_tiers(&self) -> Result<Vec<SkillTierRow>>;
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
    async fn list_skill_usage(&self) -> Result<Vec<SkillUsageRow>>;
    async fn pin_skill(&self, skill_name: &str) -> Result<()>;
    async fn unpin_skill(&self, skill_name: &str) -> Result<bool>;
    async fn list_pinned_skills(&self) -> Result<Vec<String>>;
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

#[async_trait]
impl SkillRepository for Store {
    async fn list_skills(&self) -> Result<Vec<SkillRow>> {
        Store::list_skills(self).await
    }
    async fn register_skill(
        &self,
        name: &str,
        description: &str,
        path: Option<&str>,
    ) -> Result<()> {
        Store::register_skill(self, name, description, path).await
    }
    async fn update_skill_description(&self, name: &str, description: &str) -> Result<bool> {
        Store::update_skill_description(self, name, description).await
    }
    async fn remove_skill(&self, name: &str) -> Result<bool> {
        Store::remove_skill(self, name).await
    }
    async fn get_skill_tier(&self, name: &str) -> Result<Option<SkillTierRow>> {
        Store::get_skill_tier(self, name).await
    }
    async fn set_skill_tier(
        &self,
        name: &str,
        tier: SkillTier,
        reason: Option<&str>,
    ) -> Result<()> {
        Store::set_skill_tier(self, name, tier, reason).await
    }
    async fn list_skill_tiers(&self) -> Result<Vec<SkillTierRow>> {
        Store::list_skill_tiers(self).await
    }
    async fn insert_skill_proposal(&self, row: &SkillProposalRow) -> Result<()> {
        Store::insert_skill_proposal(self, row).await
    }
    async fn list_skill_proposals(
        &self,
        skill: Option<&str>,
        state: Option<&str>,
    ) -> Result<Vec<SkillProposalRow>> {
        Store::list_skill_proposals(self, skill, state).await
    }
    async fn get_skill_proposal(&self, id: &str) -> Result<Option<SkillProposalRow>> {
        Store::get_skill_proposal(self, id).await
    }
    async fn review_skill_proposal(
        &self,
        id: &str,
        state: &str,
        by: &str,
        note: Option<&str>,
    ) -> Result<bool> {
        Store::review_skill_proposal(self, id, state, by, note).await
    }
    async fn record_skill_use(&self, name: &str) -> Result<()> {
        Store::record_skill_use(self, name).await
    }
    async fn list_skill_usage(&self) -> Result<Vec<SkillUsageRow>> {
        Store::list_skill_usage(self).await
    }
    async fn pin_skill(&self, name: &str) -> Result<()> {
        Store::pin_skill(self, name).await
    }
    async fn unpin_skill(&self, name: &str) -> Result<bool> {
        Store::unpin_skill(self, name).await
    }
    async fn list_pinned_skills(&self) -> Result<Vec<String>> {
        Store::list_pinned_skills(self).await
    }
    async fn insert_skill_revision(&self, row: &SkillRevisionRow) -> Result<()> {
        Store::insert_skill_revision(self, row).await
    }
    async fn list_skill_revisions(&self, name: &str) -> Result<Vec<SkillRevisionRow>> {
        Store::list_skill_revisions(self, name).await
    }
    async fn next_skill_version(&self, name: &str) -> Result<i64> {
        Store::next_skill_version(self, name).await
    }
    async fn insert_skill_graph_edge(&self, from: &str, to: &str, relation: &str) -> Result<()> {
        Store::insert_skill_graph_edge(self, from, to, relation).await
    }
    async fn list_skill_graph(&self) -> Result<Vec<SkillGraphRow>> {
        Store::list_skill_graph(self).await
    }
    async fn insert_skill_curator_log(&self, row: &SkillCuratorRow) -> Result<()> {
        Store::insert_skill_curator_log(self, row).await
    }
    async fn list_skill_curator_log(&self, limit: usize) -> Result<Vec<SkillCuratorRow>> {
        Store::list_skill_curator_log(self, limit).await
    }
}
