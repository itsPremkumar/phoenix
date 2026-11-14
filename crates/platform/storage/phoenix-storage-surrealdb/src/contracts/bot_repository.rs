//! Owner-scoped bot and swarm lifecycle, workforce events, and dispatch contracts.

use crate::{
    BotPatch, BotProfileProposalRow, BotProfileRevisionRow, BotRow, BotUsageTotals, KillSwitchRow,
    SwarmBudget, SwarmMemberRow, SwarmPlanRevisionRow, SwarmRow, SwarmStrategy,
    SwarmTaskHandoffRow, SwarmTaskRow, WorkforceEventRow,
};
use async_trait::async_trait;
use phoenix_core::{Budget, GoalId, Result, SwarmState};
use std::sync::Arc;

#[async_trait]
pub trait BotRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRepository>;
    async fn create_bot(
        &self,
        name: &str,
        display_name: Option<&str>,
        role: &str,
        soul: Option<&str>,
        model: Option<&str>,
        department: Option<&str>,
        capabilities: &[String],
        toolsets: &[String],
        skills: &[String],
        budget: Option<Budget>,
        max_concurrency: u32,
        metadata: Option<&serde_json::Value>,
        actor: &str,
    ) -> Result<BotRow>;
    async fn get_bot(&self, id: &str) -> Result<Option<BotRow>>;
    async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>>;
    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotRow>>;
    async fn patch_bot(&self, id: &str, patch: BotPatch, actor: &str) -> Result<BotRow>;
    /// Record that a bot reported in, and what it is working on.
    ///
    /// This is how the fleet learns that a bot is alive. Without it the fleet
    /// can only guess from the row's age.
    async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> Result<BotRow>;
    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow>;
    async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotRow>;
    async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotRow>;
    async fn archive_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow>;
    /// Remove a bot row outright, with its model config and routines.
    ///
    /// Archive keeps the profile for history; delete is the operator's "this
    /// bot should never come back". Returns whether a row was removed.
    async fn delete_bot(&self, id: &str, actor: &str) -> Result<bool>;
    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>>;

    // ------------------------------------------------- the evolution pipeline

    /// Draft a profile proposal: a pending review artifact. Nothing about the
    /// active profile changes here — the proposal is the thing an operator
    /// reviews.
    async fn create_bot_profile_proposal(
        &self,
        bot_id: &str,
        base_version: i64,
        proposed_soul: Option<&str>,
        rationale: &str,
        evidence: Option<&str>,
        proposer: &str,
    ) -> Result<BotProfileProposalRow>;
    /// The bot's proposals, newest first, optionally filtered by state.
    async fn list_bot_profile_proposals(
        &self,
        bot_id: &str,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotProfileProposalRow>>;
    /// Review a pending proposal. Approval with a proposed soul APPLIES it —
    /// the soul is patched through the normal path (which journals a soul
    /// revision), so an approved proposal is traceable end to end.
    async fn review_bot_profile_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
        approve: bool,
        reviewer: &str,
        review_note: Option<&str>,
    ) -> Result<BotProfileProposalRow>;
    /// Restore the soul recorded at `target_revision` as a new revision.
    async fn rollback_bot_profile(
        &self,
        bot_id: &str,
        target_revision: i64,
        actor: &str,
        reason: &str,
    ) -> Result<(BotRow, BotProfileRevisionRow)>;
    async fn bot_usage_totals(&self, bot_id: &str) -> Result<BotUsageTotals>;
    async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<u64>;
    async fn bot_events(&self, bot_id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>>;
    async fn get_kill_switch(&self) -> Result<KillSwitchRow>;
    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchRow>;
}

#[async_trait]
pub trait SwarmRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository>;
    async fn create_swarm(
        &self,
        goal_id: GoalId,
        strategy: SwarmStrategy,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> Result<SwarmRow>;
    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>>;
    async fn list_swarms(
        &self,
        goal_id: Option<GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRow>>;
    async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<SwarmMemberRow>>;
    async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>>;
    async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> Result<Vec<SwarmPlanRevisionRow>>;
    async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> Result<SwarmPlanRevisionRow>;
    async fn review_swarm_plan(
        &self,
        swarm_id: &str,
        revision_id: &str,
        approve: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> Result<SwarmPlanRevisionRow>;
    async fn approve_swarm_plan_with_tasks(
        &self,
        swarm_id: &str,
        revision_id: &str,
        reviewer: &str,
        note: Option<&str>,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
    ) -> Result<SwarmPlanRevisionRow>;
    async fn record_swarm_task_checkpoint(
        &self,
        swarm_id: &str,
        task_id: &str,
        actor: &str,
        summary: &str,
        artifacts: &serde_json::Value,
    ) -> Result<()>;
    async fn reassign_swarm_task(
        &self,
        swarm_id: &str,
        task_id: &str,
        bot_id: &str,
        actor: &str,
        reason: &str,
        salvage_exhausted: bool,
    ) -> Result<SwarmTaskHandoffRow>;
    async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> Result<SwarmMemberRow>;
    async fn start_swarm(&self, id: &str, actor: &str) -> Result<(SwarmRow, usize)>;
    async fn transition_swarm_state(
        &self,
        id: &str,
        next: SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<SwarmRow>;
    async fn swarm_events(&self, id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>>;
    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()>;
    async fn settle_swarms_for_goal(&self, goal_id: GoalId) -> Result<Vec<(String, SwarmState)>>;
}
