// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

    #[allow(unused_variables)]
    pub async fn list_swarm_tasks(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workforce::SwarmTaskRow>> {
        self.repositories.swarms.list_swarm_tasks(swarm_id).await
    }

    #[allow(unused_variables)]
    pub async fn record_swarm_task_checkpoint(
        &self,
        swarm_id: &str,
        task_id: &str,
        actor: &str,
        summary: &str,
        artifacts: &serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .swarms
            .record_swarm_task_checkpoint(swarm_id, task_id, actor, summary, artifacts)
            .await
    }

    #[allow(unused_variables)]
    pub async fn reassign_swarm_task(
        &self,
        swarm_id: &str,
        task_id: &str,
        bot_id: &str,
        actor: &str,
        reason: &str,
        salvage_exhausted: bool,
    ) -> phoenix_core::Result<crate::workforce::SwarmTaskHandoffRow> {
        self.repositories
            .swarms
            .reassign_swarm_task(swarm_id, task_id, bot_id, actor, reason, salvage_exhausted)
            .await
    }

    #[allow(unused_variables)]
    pub async fn create_swarm(
        &self,
        goal_id: phoenix_core::GoalId,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<crate::workforce::SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::SwarmRow> {
        self.repositories
            .swarms
            .create_swarm(
                goal_id,
                crate::SwarmStrategy::default(),
                name,
                max_concurrency,
                budget,
                plan_summary,
                members,
                actor,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn create_swarm_with_strategy(
        &self,
        goal_id: phoenix_core::GoalId,
        strategy: crate::workforce::SwarmStrategy,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<crate::workforce::SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::SwarmRow> {
        self.repositories
            .swarms
            .create_swarm(
                goal_id,
                strategy,
                name,
                max_concurrency,
                budget,
                plan_summary,
                members,
                actor,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_swarm(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workforce::SwarmRow>> {
        self.repositories.swarms.get_swarm(id).await
    }

    #[allow(unused_variables)]
    pub async fn insert_swarm(
        &self,
        swarm: &crate::workforce::SwarmRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_swarm")
    }

    #[allow(unused_variables)]
    pub async fn task_swarm_budget(
        &self,
        task_id: phoenix_core::TaskId,
    ) -> phoenix_core::Result<Option<crate::workforce::SwarmBudgetState>> {
        self.repositories.tasks.task_swarm_budget(task_id).await
    }

    #[allow(unused_variables)]
    pub async fn list_swarms(
        &self,
        goal_id: Option<phoenix_core::GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::SwarmRow>> {
        self.repositories
            .swarms
            .list_swarms(goal_id, state, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::SwarmPlanRevisionRow>> {
        self.repositories
            .swarms
            .list_swarm_plan_revisions(swarm_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> phoenix_core::Result<crate::workforce::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .propose_swarm_plan(swarm_id, base_version, plan_json, rationale, proposer)
            .await
    }

    #[allow(unused_variables)]
    pub async fn review_swarm_plan(
        &self,
        swarm_id: &str,
        revision_id: &str,
        approve: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .review_swarm_plan(swarm_id, revision_id, approve, reviewer, note)
            .await
    }

    #[allow(unused_variables)]
    pub async fn approve_swarm_plan_with_tasks(
        &self,
        swarm_id: &str,
        revision_id: &str,
        reviewer: &str,
        note: Option<&str>,
        goal_id: phoenix_core::GoalId,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
    ) -> phoenix_core::Result<crate::workforce::SwarmPlanRevisionRow> {
        let swarm = self
            .repositories
            .swarms
            .get_swarm(swarm_id)
            .await?
            .ok_or_else(|| PhoenixError::NotFound {
                entity: "swarm",
                id: swarm_id.into(),
            })?;
        if swarm.goal_id != goal_id.to_string() {
            return Err(PhoenixError::Invalid(
                "swarm plan must address the swarm's own goal".into(),
            ));
        }
        self.repositories
            .swarms
            .approve_swarm_plan_with_tasks(
                swarm_id,
                revision_id,
                reviewer,
                note,
                plan_json,
                tasks,
                dependencies,
            )
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_swarm_members(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workforce::SwarmMemberRow>> {
        self.repositories.swarms.list_swarm_members(swarm_id).await
    }

    #[allow(unused_variables)]
    pub async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::SwarmMemberRow> {
        self.repositories
            .swarms
            .add_swarm_member(swarm_id, bot_id, role, actor)
            .await
    }

    #[allow(unused_variables)]
    pub async fn remove_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .swarms
            .remove_swarm_member(swarm_id, bot_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn start_swarm(
        &self,
        swarm_id: &str,
        actor: &str,
    ) -> phoenix_core::Result<(crate::workforce::SwarmRow, usize)> {
        self.repositories.swarms.start_swarm(swarm_id, actor).await
    }

    #[allow(unused_variables)]
    pub async fn transition_swarm_state(
        &self,
        swarm_id: &str,
        next: phoenix_core::SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::SwarmRow> {
        self.repositories
            .swarms
            .transition_swarm_state(swarm_id, next, actor, reason)
            .await
    }

    #[allow(unused_variables)]
    pub async fn settle_swarms_for_goal(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, phoenix_core::SwarmState)>> {
        self.repositories
            .swarms
            .settle_swarms_for_goal(goal_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn swarm_events(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::WorkforceEventRow>> {
        self.repositories.swarms.swarm_events(swarm_id, limit).await
    }

    #[allow(unused_variables)]
    pub async fn insert_swarm_incident(
        &self,
        row: &crate::workforce_surface::SwarmIncidentRow,
    ) -> phoenix_core::Result<()> {
        unavailable("insert_swarm_incident")
    }

    #[allow(unused_variables)]
    pub async fn list_swarm_incidents(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::workforce_surface::SwarmIncidentRow>> {
        unavailable("list_swarm_incidents")
    }

#[async_trait::async_trait]
impl crate::SwarmRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn SwarmRepository> {
        self.repositories.swarms.scoped_to(owner_id)
    }
    async fn create_swarm(
        &self,
        goal_id: phoenix_core::GoalId,
        strategy: crate::SwarmStrategy,
        name: Option<&str>,
        max_concurrency: u32,
        budget: Option<crate::SwarmBudget>,
        plan_summary: Option<&str>,
        members: &[(String, Option<String>)],
        actor: &str,
    ) -> phoenix_core::Result<crate::SwarmRow> {
        self.repositories
            .swarms
            .create_swarm(
                goal_id,
                strategy,
                name,
                max_concurrency,
                budget,
                plan_summary,
                members,
                actor,
            )
            .await
    }
    async fn get_swarm(&self, id: &str) -> phoenix_core::Result<Option<crate::SwarmRow>> {
        self.repositories.swarms.get_swarm(id).await
    }
    async fn list_swarms(
        &self,
        goal_id: Option<phoenix_core::GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SwarmRow>> {
        self.repositories
            .swarms
            .list_swarms(goal_id, state, limit)
            .await
    }
    async fn list_swarm_members(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::SwarmMemberRow>> {
        self.repositories.swarms.list_swarm_members(swarm_id).await
    }
    async fn list_swarm_tasks(
        &self,
        swarm_id: &str,
    ) -> phoenix_core::Result<Vec<crate::SwarmTaskRow>> {
        self.repositories.swarms.list_swarm_tasks(swarm_id).await
    }
    async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::SwarmPlanRevisionRow>> {
        self.repositories
            .swarms
            .list_swarm_plan_revisions(swarm_id, limit)
            .await
    }
    async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> phoenix_core::Result<crate::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .propose_swarm_plan(swarm_id, base_version, plan_json, rationale, proposer)
            .await
    }
    async fn review_swarm_plan(
        &self,
        swarm_id: &str,
        revision_id: &str,
        approve: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<crate::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .review_swarm_plan(swarm_id, revision_id, approve, reviewer, note)
            .await
    }
    async fn approve_swarm_plan_with_tasks(
        &self,
        swarm_id: &str,
        revision_id: &str,
        reviewer: &str,
        note: Option<&str>,
        plan_json: String,
        tasks: Vec<crate::TaskRow>,
        dependencies: Vec<(phoenix_core::TaskId, Vec<phoenix_core::TaskId>)>,
    ) -> phoenix_core::Result<crate::SwarmPlanRevisionRow> {
        self.repositories
            .swarms
            .approve_swarm_plan_with_tasks(
                swarm_id,
                revision_id,
                reviewer,
                note,
                plan_json,
                tasks,
                dependencies,
            )
            .await
    }
    async fn record_swarm_task_checkpoint(
        &self,
        swarm_id: &str,
        task_id: &str,
        actor: &str,
        summary: &str,
        artifacts: &serde_json::Value,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .swarms
            .record_swarm_task_checkpoint(swarm_id, task_id, actor, summary, artifacts)
            .await
    }
    async fn reassign_swarm_task(
        &self,
        swarm_id: &str,
        task_id: &str,
        bot_id: &str,
        actor: &str,
        reason: &str,
        salvage_exhausted: bool,
    ) -> phoenix_core::Result<crate::SwarmTaskHandoffRow> {
        self.repositories
            .swarms
            .reassign_swarm_task(swarm_id, task_id, bot_id, actor, reason, salvage_exhausted)
            .await
    }
    async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> phoenix_core::Result<crate::SwarmMemberRow> {
        self.repositories
            .swarms
            .add_swarm_member(swarm_id, bot_id, role, actor)
            .await
    }
    async fn start_swarm(
        &self,
        id: &str,
        actor: &str,
    ) -> phoenix_core::Result<(crate::SwarmRow, usize)> {
        self.repositories.swarms.start_swarm(id, actor).await
    }
    async fn transition_swarm_state(
        &self,
        id: &str,
        next: phoenix_core::SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::SwarmRow> {
        self.repositories
            .swarms
            .transition_swarm_state(id, next, actor, reason)
            .await
    }
    async fn swarm_events(
        &self,
        id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkforceEventRow>> {
        self.repositories.swarms.swarm_events(id, limit).await
    }
    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> phoenix_core::Result<()> {
        self.repositories
            .swarms
            .remove_swarm_member(swarm_id, bot_id)
            .await
    }
    async fn settle_swarms_for_goal(
        &self,
        goal_id: phoenix_core::GoalId,
    ) -> phoenix_core::Result<Vec<(String, phoenix_core::SwarmState)>> {
        self.repositories
            .swarms
            .settle_swarms_for_goal(goal_id)
            .await
    }
}
