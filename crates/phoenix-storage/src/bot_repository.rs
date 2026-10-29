//! Backend-neutral persistence contract for workforce bots and swarms.

use async_trait::async_trait;
use phoenix_core::{Budget, GoalId, PhoenixError, Result, SwarmState};
use std::str::FromStr;
use std::sync::Arc;

use crate::{
    BotPatch, BotProfileRevisionRow, BotRow, BotUsageTotals, KillSwitchRow, Store, SwarmBudget,
    SwarmMemberRow, SwarmPlanRevisionRow, SwarmRow, SwarmStrategy, SwarmTaskHandoffRow,
    SwarmTaskRow, WorkforceEventRow,
};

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
    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow>;
    async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotRow>;
    /// Wake a sleeping bot and record the lifecycle transition atomically.
    async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotRow>;
    async fn archive_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow>;
    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>>;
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
impl BotRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRepository> {
        Arc::new(ScopedSqliteBotRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
    }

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
    ) -> Result<BotRow> {
        Store::create_bot(
            self,
            name,
            display_name,
            role,
            soul,
            model,
            department,
            capabilities,
            toolsets,
            skills,
            budget,
            max_concurrency,
            metadata,
            actor,
        )
        .await
    }

    async fn get_bot(&self, id: &str) -> Result<Option<BotRow>> {
        Store::get_bot(self, id).await
    }

    async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>> {
        Store::get_bot_by_name(self, name).await
    }

    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotRow>> {
        Store::list_bots(self, state, department, limit).await
    }

    async fn patch_bot(&self, id: &str, patch: BotPatch, actor: &str) -> Result<BotRow> {
        Store::patch_bot(self, id, patch, actor).await
    }

    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow> {
        Store::pause_bot(self, id, reason, actor).await
    }

    async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotRow> {
        Store::resume_bot(self, id, actor).await
    }

    async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotRow> {
        Store::wake_bot(self, id, actor).await
    }

    async fn archive_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow> {
        Store::transition_bot_state(
            self,
            id,
            phoenix_core::workforce::BotState::Archived,
            actor,
            Some(reason),
        )
        .await
    }

    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>> {
        Store::list_bot_profile_revisions(self, bot_id, limit).await
    }

    async fn bot_usage_totals(&self, bot_id: &str) -> Result<BotUsageTotals> {
        Store::bot_usage_totals(self, bot_id).await
    }

    async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<u64> {
        let count = Store::bot_inbox_unread_count(self, bot_id).await?;
        u64::try_from(count)
            .map_err(|_| PhoenixError::Storage(format!("negative unread count for bot `{bot_id}`")))
    }

    async fn bot_events(&self, bot_id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        Store::bot_events(self, bot_id, limit).await
    }

    async fn get_kill_switch(&self) -> Result<KillSwitchRow> {
        Store::get_kill_switch(self).await
    }

    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchRow> {
        Store::set_kill_switch(self, active, reason, actor).await
    }
}

struct ScopedSqliteBotRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteBotRepository {
    async fn ensure_owned(&self, id: &str) -> Result<()> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Bots, id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => Ok(()),
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            }),
        }
    }
}

#[async_trait]
impl BotRepository for ScopedSqliteBotRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_string(),
        })
    }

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
    ) -> Result<BotRow> {
        let row = self
            .store
            .create_bot(
                name,
                display_name,
                role,
                soul,
                model,
                department,
                capabilities,
                toolsets,
                skills,
                budget,
                max_concurrency,
                metadata,
                actor,
            )
            .await?;
        if !self
            .store
            .set_resource_owner(crate::OwnedResource::Bots, &row.id, &self.owner_id)
            .await?
        {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: row.id,
            });
        }
        Ok(row)
    }

    async fn get_bot(&self, id: &str) -> Result<Option<BotRow>> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Bots, id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                self.store.get_bot(id).await
            }
            Some(_) | None => Ok(None),
        }
    }

    async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>> {
        let bot = self.store.get_bot_by_name(name).await?;
        if let Some(ref bot) = bot {
            match self
                .store
                .resource_owner(crate::OwnedResource::Bots, &bot.id)
                .await?
            {
                Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                    Ok(Some(bot.clone()))
                }
                _ => Ok(None),
            }
        } else {
            Ok(None)
        }
    }

    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotRow>> {
        let ids = self
            .store
            .list_owned_ids(crate::OwnedResource::Bots, &self.owner_id, limit)
            .await?;
        let allowed = ids.into_iter().collect::<std::collections::HashSet<_>>();
        Ok(self
            .store
            .list_bots(state, department, limit)
            .await?
            .into_iter()
            .filter(|row| allowed.contains(&row.id))
            .collect())
    }

    async fn patch_bot(&self, id: &str, patch: BotPatch, actor: &str) -> Result<BotRow> {
        self.ensure_owned(id).await?;
        self.store.patch_bot(id, patch, actor).await
    }

    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow> {
        self.ensure_owned(id).await?;
        self.store.pause_bot(id, reason, actor).await
    }

    async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotRow> {
        self.ensure_owned(id).await?;
        self.store.resume_bot(id, actor).await
    }

    async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotRow> {
        self.ensure_owned(id).await?;
        self.store.wake_bot(id, actor).await
    }

    async fn archive_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotRow> {
        self.ensure_owned(id).await?;
        self.store
            .transition_bot_state(
                id,
                phoenix_core::workforce::BotState::Archived,
                actor,
                Some(reason),
            )
            .await
    }

    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>> {
        self.ensure_owned(bot_id).await?;
        self.store.list_bot_profile_revisions(bot_id, limit).await
    }

    async fn bot_usage_totals(&self, bot_id: &str) -> Result<BotUsageTotals> {
        self.ensure_owned(bot_id).await?;
        self.store.bot_usage_totals(bot_id).await
    }

    async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<u64> {
        self.ensure_owned(bot_id).await?;
        let count = self.store.bot_inbox_unread_count(bot_id).await?;
        u64::try_from(count)
            .map_err(|_| PhoenixError::Storage(format!("negative unread count for bot `{bot_id}`")))
    }

    async fn bot_events(&self, bot_id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        self.ensure_owned(bot_id).await?;
        self.store.bot_events(bot_id, limit).await
    }

    async fn get_kill_switch(&self) -> Result<KillSwitchRow> {
        self.store.get_kill_switch().await
    }

    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchRow> {
        self.store.set_kill_switch(active, reason, actor).await
    }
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
    /// Approve a plan revision and atomically install its executable task DAG.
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
    /// Append an immutable task progress checkpoint to the swarm event stream.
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

#[async_trait]
impl SwarmRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository> {
        Arc::new(ScopedSqliteSwarmRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
    }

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
    ) -> Result<SwarmRow> {
        Store::create_swarm_with_strategy(
            self,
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

    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>> {
        Store::get_swarm(self, id).await
    }

    async fn list_swarms(
        &self,
        goal_id: Option<GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRow>> {
        Store::list_swarms(self, goal_id, state, limit).await
    }

    async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<crate::SwarmMemberRow>> {
        Store::list_swarm_members(self, swarm_id).await
    }

    async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>> {
        Store::list_swarm_tasks(self, swarm_id).await
    }

    async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> Result<Vec<SwarmPlanRevisionRow>> {
        Store::list_swarm_plan_revisions(self, swarm_id, limit).await
    }

    async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> Result<SwarmPlanRevisionRow> {
        Store::propose_swarm_plan(self, swarm_id, base_version, plan_json, rationale, proposer)
            .await
    }

    async fn review_swarm_plan(
        &self,
        swarm_id: &str,
        revision_id: &str,
        approve: bool,
        reviewer: &str,
        note: Option<&str>,
    ) -> Result<SwarmPlanRevisionRow> {
        Store::review_swarm_plan(self, swarm_id, revision_id, approve, reviewer, note).await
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
    ) -> Result<SwarmPlanRevisionRow> {
        let swarm =
            Store::get_swarm(self, swarm_id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "swarm",
                    id: swarm_id.to_owned(),
                })?;
        let goal_id = GoalId::from_str(&swarm.goal_id)
            .map_err(|_| PhoenixError::Invalid("swarm has an invalid goal id".into()))?;
        Store::approve_swarm_plan_with_tasks(
            self,
            swarm_id,
            revision_id,
            reviewer,
            note,
            goal_id,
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
    ) -> Result<()> {
        Store::record_swarm_task_checkpoint(self, swarm_id, task_id, actor, summary, artifacts)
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
    ) -> Result<SwarmTaskHandoffRow> {
        Store::reassign_swarm_task(
            self,
            swarm_id,
            task_id,
            bot_id,
            actor,
            reason,
            salvage_exhausted,
        )
        .await
    }

    async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> Result<SwarmMemberRow> {
        Store::add_swarm_member(self, swarm_id, bot_id, role, actor).await
    }

    async fn start_swarm(&self, id: &str, actor: &str) -> Result<(SwarmRow, usize)> {
        Store::start_swarm(self, id, actor).await
    }

    async fn transition_swarm_state(
        &self,
        id: &str,
        next: SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<SwarmRow> {
        Store::transition_swarm_state(self, id, next, actor, reason).await
    }

    async fn swarm_events(&self, id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        Store::swarm_events(self, id, limit).await
    }

    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()> {
        Store::remove_swarm_member(self, swarm_id, bot_id).await
    }

    async fn settle_swarms_for_goal(&self, goal_id: GoalId) -> Result<Vec<(String, SwarmState)>> {
        Store::settle_swarms_for_goal(self, goal_id).await
    }
}

struct ScopedSqliteSwarmRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteSwarmRepository {
    async fn ensure_swarm_owned(&self, id: &str) -> Result<()> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Swarms, id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => Ok(()),
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "swarm",
                id: id.to_string(),
            }),
        }
    }

    async fn ensure_bot_owned(&self, id: &str) -> Result<()> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Bots, id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => Ok(()),
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            }),
        }
    }
}

#[async_trait]
impl SwarmRepository for ScopedSqliteSwarmRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_string(),
        })
    }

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
    ) -> Result<SwarmRow> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Goals, &goal_id.to_string())
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => (),
            _ => {
                return Err(PhoenixError::NotFound {
                    entity: "goal",
                    id: goal_id.to_string(),
                });
            }
        }
        for (bot_id, _) in members {
            self.ensure_bot_owned(bot_id).await?;
        }
        let row = self
            .store
            .create_swarm_with_strategy(
                goal_id,
                strategy,
                name,
                max_concurrency,
                budget,
                plan_summary,
                members,
                actor,
            )
            .await?;
        if !self
            .store
            .set_resource_owner(crate::OwnedResource::Swarms, &row.id, &self.owner_id)
            .await?
        {
            return Err(PhoenixError::NotFound {
                entity: "swarm",
                id: row.id,
            });
        }
        Ok(row)
    }

    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Swarms, id)
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                self.store.get_swarm(id).await
            }
            Some(_) | None => Ok(None),
        }
    }

    async fn list_swarms(
        &self,
        goal_id: Option<GoalId>,
        state: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SwarmRow>> {
        let ids = self
            .store
            .list_owned_ids(crate::OwnedResource::Swarms, &self.owner_id, limit)
            .await?;
        let allowed = ids.into_iter().collect::<std::collections::HashSet<_>>();
        Ok(self
            .store
            .list_swarms(goal_id, state, limit)
            .await?
            .into_iter()
            .filter(|row| allowed.contains(&row.id))
            .collect())
    }

    async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<crate::SwarmMemberRow>> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store.list_swarm_members(swarm_id).await
    }

    async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store.list_swarm_tasks(swarm_id).await
    }

    async fn list_swarm_plan_revisions(
        &self,
        swarm_id: &str,
        limit: usize,
    ) -> Result<Vec<SwarmPlanRevisionRow>> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store.list_swarm_plan_revisions(swarm_id, limit).await
    }

    async fn propose_swarm_plan(
        &self,
        swarm_id: &str,
        base_version: i64,
        plan_json: &str,
        rationale: &str,
        proposer: &str,
    ) -> Result<SwarmPlanRevisionRow> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store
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
    ) -> Result<SwarmPlanRevisionRow> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store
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
    ) -> Result<SwarmPlanRevisionRow> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store
            .approve_swarm_plan_with_tasks(
                swarm_id,
                revision_id,
                reviewer,
                note,
                self.store
                    .get_swarm(swarm_id)
                    .await?
                    .ok_or_else(|| PhoenixError::NotFound {
                        entity: "swarm",
                        id: swarm_id.to_owned(),
                    })?
                    .goal_id
                    .parse()
                    .map_err(|_| PhoenixError::Invalid("swarm has an invalid goal id".into()))?,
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
    ) -> Result<()> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store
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
    ) -> Result<SwarmTaskHandoffRow> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.ensure_bot_owned(bot_id).await?;
        self.store
            .reassign_swarm_task(swarm_id, task_id, bot_id, actor, reason, salvage_exhausted)
            .await
    }

    async fn add_swarm_member(
        &self,
        swarm_id: &str,
        bot_id: &str,
        role: Option<&str>,
        actor: &str,
    ) -> Result<SwarmMemberRow> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.ensure_bot_owned(bot_id).await?;
        self.store
            .add_swarm_member(swarm_id, bot_id, role, actor)
            .await
    }

    async fn start_swarm(&self, id: &str, actor: &str) -> Result<(SwarmRow, usize)> {
        self.ensure_swarm_owned(id).await?;
        self.store.start_swarm(id, actor).await
    }

    async fn transition_swarm_state(
        &self,
        id: &str,
        next: SwarmState,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<SwarmRow> {
        self.ensure_swarm_owned(id).await?;
        self.store
            .transition_swarm_state(id, next, actor, reason)
            .await
    }

    async fn swarm_events(&self, id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        self.ensure_swarm_owned(id).await?;
        self.store.swarm_events(id, limit).await
    }

    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.ensure_bot_owned(bot_id).await?;
        self.store.remove_swarm_member(swarm_id, bot_id).await
    }

    async fn settle_swarms_for_goal(&self, goal_id: GoalId) -> Result<Vec<(String, SwarmState)>> {
        match self
            .store
            .resource_owner(crate::OwnedResource::Goals, &goal_id.to_string())
            .await?
        {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => (),
            _ => {
                return Err(PhoenixError::NotFound {
                    entity: "goal",
                    id: goal_id.to_string(),
                });
            }
        }
        self.store.settle_swarms_for_goal(goal_id).await
    }
}
