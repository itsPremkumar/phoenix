// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use phoenix_core::PhoenixError;

impl Store {
    pub async fn create_subagent_batch(
        &self,
        goal_id: Option<phoenix_core::GoalId>,
        prompts: &[String],
        budget_json: Option<&str>,
    ) -> phoenix_core::Result<crate::batches::SubagentBatch> {
        self.repositories
            .batches
            .create(goal_id, prompts, budget_json)
            .await
    }

    pub async fn set_subagent_batch_state(
        &self,
        id: &str,
        state: &str,
        worker_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .batches
            .set_state(id, state, worker_id)
            .await
    }

    pub async fn list_subagent_batches(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::batches::SubagentBatch>> {
        self.repositories.batches.list(state_filter, limit).await
    }

    pub async fn get_subagent_batch(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::batches::SubagentBatch>> {
        self.repositories.batches.get(id).await
    }

    pub async fn append_agent_heartbeat(
        &self,
        run_id: phoenix_core::RunId,
        note: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .runs
            .append_agent_heartbeat(run_id, note)
            .await
    }

    pub async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::BotProfileRevisionRow>> {
        self.repositories
            .bots
            .list_bot_profile_revisions(bot_id, limit)
            .await
    }

    pub async fn list_bot_profile_proposals(
        &self,
        bot_id: &str,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::BotProfileProposalRow>> {
        self.repositories
            .bots
            .list_bot_profile_proposals(bot_id, state, limit)
            .await
    }

    pub async fn create_bot_profile_proposal(
        &self,
        bot_id: &str,
        base_version: i64,
        proposed_soul: Option<&str>,
        rationale: &str,
        evidence: Option<&str>,
        proposer: &str,
    ) -> phoenix_core::Result<crate::workforce::BotProfileProposalRow> {
        self.repositories
            .bots
            .create_bot_profile_proposal(
                bot_id,
                base_version,
                proposed_soul,
                rationale,
                evidence,
                proposer,
            )
            .await
    }

    pub async fn review_bot_profile_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
        approve: bool,
        reviewer: &str,
        review_note: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::BotProfileProposalRow> {
        self.repositories
            .bots
            .review_bot_profile_proposal(bot_id, proposal_id, approve, reviewer, review_note)
            .await
    }

    pub async fn rollback_bot_profile(
        &self,
        bot_id: &str,
        target_revision: i64,
        actor: &str,
        reason: &str,
    ) -> phoenix_core::Result<(
        crate::workforce::BotRow,
        crate::workforce::BotProfileRevisionRow,
    )> {
        self.repositories
            .bots
            .rollback_bot_profile(bot_id, target_revision, actor, reason)
            .await
    }

    pub async fn create_bot(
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
        budget: Option<phoenix_core::Budget>,
        max_concurrency: u32,
        metadata: Option<&serde_json::Value>,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories
            .bots
            .create_bot(crate::BotSpec {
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
            })
            .await
    }

    pub async fn get_bot(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::workforce::BotRow>> {
        self.repositories.bots.get_bot(id).await
    }

    pub async fn insert_bot(&self, _bot: &crate::workforce::BotRow) -> phoenix_core::Result<()> {
        unavailable("insert_bot")
    }

    pub async fn get_bot_by_name(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::workforce::BotRow>> {
        self.repositories.bots.get_bot_by_name(name).await
    }

    pub async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::BotRow>> {
        self.repositories
            .bots
            .list_bots(state, department, limit)
            .await
    }

    pub async fn patch_bot(
        &self,
        id: &str,
        patch: crate::workforce::BotPatch,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories.bots.patch_bot(id, patch, actor).await
    }

    pub async fn transition_bot_state(
        &self,
        id: &str,
        next: phoenix_core::BotState,
        actor: &str,
        reason: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        let current =
            self.repositories
                .bots
                .get_bot(id)
                .await?
                .ok_or_else(|| PhoenixError::NotFound {
                    entity: "bot",
                    id: id.to_string(),
                })?;
        // A pause is a flag on the profile, not a stored state, so a paused bot
        // is `suspended` for the lifecycle table whatever its state column says.
        let from = if current.paused_at.is_some() {
            phoenix_core::BotState::Suspended
        } else {
            phoenix_core::BotState::parse(&current.state).ok_or_else(|| {
                PhoenixError::Invalid(format!("bot `{id}` has unknown state `{}`", current.state))
            })?
        };
        if from == next {
            return Ok(current);
        }
        // The lifecycle table is the one authority for which transitions exist;
        // the repository operations below only carry out an admitted target.
        from.transition_to(next)?;
        match next {
            phoenix_core::BotState::Active => {
                let row = if current.paused_at.is_some() {
                    self.repositories.bots.resume_bot(id, actor).await?
                } else {
                    current
                };
                if row.state == "sleeping" {
                    self.repositories.bots.wake_bot(id, actor).await
                } else {
                    Ok(row)
                }
            }
            // No repository operation puts a bot to sleep; saying so is
            // better than reporting a transition that never happened.
            phoenix_core::BotState::Sleeping => Err(PhoenixError::Invalid(
                "the bot repository has no operation that puts a bot to sleep".into(),
            )),
            phoenix_core::BotState::Suspended => {
                self.repositories
                    .bots
                    .pause_bot(id, reason.unwrap_or("suspended by the operator"), actor)
                    .await
            }
            phoenix_core::BotState::Archived => {
                self.repositories
                    .bots
                    .archive_bot(id, reason.unwrap_or("archived by the operator"), actor)
                    .await
            }
        }
    }

    pub async fn wake_bot(
        &self,
        id: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories.bots.wake_bot(id, actor).await
    }

    pub async fn pause_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories.bots.pause_bot(id, reason, actor).await
    }

    pub async fn resume_bot(
        &self,
        id: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories.bots.resume_bot(id, actor).await
    }

    pub async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::BotRow> {
        self.repositories
            .bots
            .heartbeat_bot(id, task_id, details)
            .await
    }

    pub async fn bot_events(
        &self,
        id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::WorkforceEventRow>> {
        self.repositories.bots.bot_events(id, limit).await
    }

    pub async fn get_kill_switch(&self) -> phoenix_core::Result<crate::workforce::KillSwitchRow> {
        self.repositories.bots.get_kill_switch().await
    }

    pub async fn kill_switch_active(&self) -> phoenix_core::Result<bool> {
        self.repositories
            .bots
            .get_kill_switch()
            .await
            .map(|state| state.active)
    }

    pub async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> phoenix_core::Result<crate::workforce::KillSwitchRow> {
        self.repositories
            .bots
            .set_kill_switch(active, reason, actor)
            .await
    }

    pub async fn bot_usage_totals(
        &self,
        id: &str,
    ) -> phoenix_core::Result<crate::workforce::BotUsageTotals> {
        self.repositories.bots.bot_usage_totals(id).await
    }

    pub async fn send_agent_message(
        &self,
        swarm_id: Option<&str>,
        topic: Option<&str>,
        from_bot: &str,
        to_bot: Option<&str>,
        kind: Option<&str>,
        content: &str,
        payload: Option<&serde_json::Value>,
        correlation_id: Option<&str>,
    ) -> phoenix_core::Result<crate::workforce::AgentMessageRow> {
        self.repositories
            .agent_messages
            .send_agent_message(crate::AgentMessageDraft {
                swarm_id,
                topic,
                from_bot,
                to_bot,
                kind,
                content,
                payload,
                correlation_id,
            })
            .await
    }

    pub async fn list_agent_messages(
        &self,
        swarm_id: Option<&str>,
        to_bot: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .list_agent_messages(swarm_id, to_bot, limit)
            .await
    }

    pub async fn bot_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::workforce::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .bot_inbox(bot_id, unread_only, limit)
            .await
    }

    pub async fn bot_inbox_unread_count(&self, bot_id: &str) -> phoenix_core::Result<i64> {
        let count = self
            .repositories
            .bots
            .bot_inbox_unread_count(bot_id)
            .await?;
        i64::try_from(count).map_err(|_| PhoenixError::Storage("bot inbox count overflowed".into()))
    }

    pub async fn mark_agent_message_read(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<crate::workforce::AgentMessageRow> {
        self.repositories
            .agent_messages
            .mark_agent_message_read(message_id, bot_id)
            .await
    }

    pub async fn ack_agent_message(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<crate::workforce::AgentMessageRow> {
        self.repositories
            .agent_messages
            .ack_agent_message(message_id, bot_id)
            .await
    }

    pub async fn insert_bot_routine(
        &self,
        row: &crate::workforce_surface::BotRoutineRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.bot_config.insert_routine(row).await
    }

    pub async fn list_bot_routines(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Vec<crate::workforce_surface::BotRoutineRow>> {
        self.repositories.bot_config.list_routines(bot_name).await
    }

    pub async fn delete_bot_routine(
        &self,
        bot_name: &str,
        name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .bot_config
            .delete_routine(bot_name, name)
            .await
    }

    pub async fn set_bot_model_config(
        &self,
        row: &crate::workforce_surface::BotModelConfigRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.bot_config.set_model_config(row).await
    }

    pub async fn get_bot_model_config(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::workforce_surface::BotModelConfigRow>> {
        self.repositories
            .bot_config
            .get_model_config(bot_name)
            .await
    }

    pub async fn delete_bot_model_config(&self, bot_name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .bot_config
            .delete_model_config(bot_name)
            .await
    }

    pub async fn upsert_managed_subagent(
        &self,
        row: &crate::workforce_surface::ManagedSubagentRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.managed_subagents.upsert(row).await
    }

    pub async fn get_managed_subagent(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::workforce_surface::ManagedSubagentRow>> {
        self.repositories.managed_subagents.get(name).await
    }

    pub async fn list_managed_subagents(
        &self,
    ) -> phoenix_core::Result<Vec<crate::workforce_surface::ManagedSubagentRow>> {
        self.repositories.managed_subagents.list().await
    }

    pub async fn set_managed_subagent_state(
        &self,
        name: &str,
        state: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_state(name, state)
            .await
    }

    pub async fn set_managed_subagent_checkpoint(
        &self,
        name: &str,
        checkpoint: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_checkpoint(name, checkpoint)
            .await
    }

    /// Store a managed subagent's result and mark it completed, addressed by
    /// the canonical `subagent_id` the control routes hand out (the record key
    /// is the name, so the repository filters the stored id).
    pub async fn set_managed_subagent_result(
        &self,
        id: &str,
        result: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_result_by_id(id, result)
            .await
    }
}

#[async_trait::async_trait]
impl crate::AgentMessageRepository for Store {
    forward_scoped_to!(agent_messages, crate::AgentMessageRepository);
    async fn send_agent_message(
        &self,
        draft: crate::AgentMessageDraft<'_>,
    ) -> phoenix_core::Result<crate::AgentMessageRow> {
        self.repositories
            .agent_messages
            .send_agent_message(draft)
            .await
    }
    async fn list_agent_messages(
        &self,
        swarm_id: Option<&str>,
        to_bot: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .list_agent_messages(swarm_id, to_bot, limit)
            .await
    }
    async fn bot_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .bot_inbox(bot_id, unread_only, limit)
            .await
    }
    async fn mark_agent_message_read(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<crate::AgentMessageRow> {
        self.repositories
            .agent_messages
            .mark_agent_message_read(message_id, bot_id)
            .await
    }
    async fn ack_agent_message(
        &self,
        message_id: &str,
        bot_id: &str,
    ) -> phoenix_core::Result<crate::AgentMessageRow> {
        self.repositories
            .agent_messages
            .ack_agent_message(message_id, bot_id)
            .await
    }
    async fn insert_owner_message(
        &self,
        message: &crate::AgentMessageRow,
    ) -> phoenix_core::Result<crate::AgentMessageRow> {
        self.repositories
            .agent_messages
            .insert_owner_message(message)
            .await
    }
    async fn list_owner_messages(
        &self,
        group_id: Option<&str>,
        participant: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .list_owner_messages(group_id, participant, limit)
            .await
    }
    async fn get_owner_message(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Option<crate::AgentMessageRow>> {
        self.repositories
            .agent_messages
            .get_owner_message(message_id)
            .await
    }
    async fn replace_owner_message(
        &self,
        message: &crate::AgentMessageRow,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .agent_messages
            .replace_owner_message(message)
            .await
    }
    async fn delete_owner_message(&self, message_id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .agent_messages
            .delete_owner_message(message_id)
            .await
    }
}

#[async_trait::async_trait]
impl crate::BotConfigRepository for Store {
    async fn mark_routine_run(
        &self,
        bot_name: &str,
        name: &str,
        ran_at: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .bot_config
            .mark_routine_run(bot_name, name, ran_at)
            .await
    }
    forward_scoped_to!(bot_config, crate::BotConfigRepository);
    async fn get_model_config(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Option<crate::BotModelConfigRow>> {
        self.repositories
            .bot_config
            .get_model_config(bot_name)
            .await
    }
    async fn set_model_config(&self, row: &crate::BotModelConfigRow) -> phoenix_core::Result<()> {
        self.repositories.bot_config.set_model_config(row).await
    }
    async fn delete_model_config(&self, bot_name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .bot_config
            .delete_model_config(bot_name)
            .await
    }
    async fn insert_routine(&self, row: &crate::BotRoutineRow) -> phoenix_core::Result<()> {
        self.repositories.bot_config.insert_routine(row).await
    }
    async fn list_routines(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Vec<crate::BotRoutineRow>> {
        self.repositories.bot_config.list_routines(bot_name).await
    }
    async fn get_routine(
        &self,
        bot_name: &str,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::BotRoutineRow>> {
        self.repositories
            .bot_config
            .get_routine(bot_name, name)
            .await
    }
    async fn update_routine(&self, row: &crate::BotRoutineRow) -> phoenix_core::Result<bool> {
        self.repositories.bot_config.update_routine(row).await
    }
    async fn delete_routine(&self, bot_name: &str, name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .bot_config
            .delete_routine(bot_name, name)
            .await
    }
    async fn list_bot_settings(
        &self,
        bot_name: &str,
    ) -> phoenix_core::Result<Vec<crate::BotSettingsRow>> {
        self.repositories
            .bot_config
            .list_bot_settings(bot_name)
            .await
    }
    async fn get_bot_setting(
        &self,
        bot_name: &str,
        section: &str,
    ) -> phoenix_core::Result<Option<crate::BotSettingsRow>> {
        self.repositories
            .bot_config
            .get_bot_setting(bot_name, section)
            .await
    }
    async fn put_bot_setting(
        &self,
        bot_name: &str,
        bot_id: &str,
        section: &str,
        value: &serde_json::Value,
        expected_version: Option<i64>,
    ) -> phoenix_core::Result<crate::BotSettingsRow> {
        self.repositories
            .bot_config
            .put_bot_setting(bot_name, bot_id, section, value, expected_version)
            .await
    }
}

#[async_trait::async_trait]
impl crate::RuntimeConfigRepository for Store {
    async fn list_runtime_config(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<Vec<crate::RuntimeConfigRow>> {
        self.repositories
            .runtime_config
            .list_runtime_config(scope)
            .await
    }
    async fn get_runtime_config(
        &self,
        scope: &str,
        section: &str,
    ) -> phoenix_core::Result<Option<crate::RuntimeConfigRow>> {
        self.repositories
            .runtime_config
            .get_runtime_config(scope, section)
            .await
    }
    async fn put_runtime_config(
        &self,
        scope: &str,
        section: &str,
        value: &serde_json::Value,
        expected_version: Option<i64>,
        source: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::RuntimeConfigRow> {
        self.repositories
            .runtime_config
            .put_runtime_config(scope, section, value, expected_version, source, actor)
            .await
    }
    async fn append_config_audit(
        &self,
        entry: &crate::RuntimeConfigAuditRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .runtime_config
            .append_config_audit(entry)
            .await
    }
    async fn list_config_audit(
        &self,
        scope: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::RuntimeConfigAuditRow>> {
        self.repositories
            .runtime_config
            .list_config_audit(scope, limit)
            .await
    }
}

#[async_trait::async_trait]
impl crate::BotRepository for Store {
    async fn create_bot_profile_proposal(
        &self,
        bot_id: &str,
        base_version: i64,
        proposed_soul: Option<&str>,
        rationale: &str,
        evidence: Option<&str>,
        proposer: &str,
    ) -> phoenix_core::Result<crate::BotProfileProposalRow> {
        self.repositories
            .bots
            .create_bot_profile_proposal(
                bot_id,
                base_version,
                proposed_soul,
                rationale,
                evidence,
                proposer,
            )
            .await
    }
    async fn list_bot_profile_proposals(
        &self,
        bot_id: &str,
        state: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BotProfileProposalRow>> {
        self.repositories
            .bots
            .list_bot_profile_proposals(bot_id, state, limit)
            .await
    }
    async fn review_bot_profile_proposal(
        &self,
        bot_id: &str,
        proposal_id: &str,
        approve: bool,
        reviewer: &str,
        review_note: Option<&str>,
    ) -> phoenix_core::Result<crate::BotProfileProposalRow> {
        self.repositories
            .bots
            .review_bot_profile_proposal(bot_id, proposal_id, approve, reviewer, review_note)
            .await
    }
    async fn rollback_bot_profile(
        &self,
        bot_id: &str,
        target_revision: i64,
        actor: &str,
        reason: &str,
    ) -> phoenix_core::Result<(crate::BotRow, crate::BotProfileRevisionRow)> {
        self.repositories
            .bots
            .rollback_bot_profile(bot_id, target_revision, actor, reason)
            .await
    }
    forward_scoped_to!(bots, BotRepository);
    async fn create_bot(&self, spec: crate::BotSpec<'_>) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.create_bot(spec).await
    }
    async fn get_bot(&self, id: &str) -> phoenix_core::Result<Option<crate::BotRow>> {
        self.repositories.bots.get_bot(id).await
    }
    async fn get_bot_by_name(&self, name: &str) -> phoenix_core::Result<Option<crate::BotRow>> {
        self.repositories.bots.get_bot_by_name(name).await
    }
    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BotRow>> {
        self.repositories
            .bots
            .list_bots(state, department, limit)
            .await
    }
    async fn count_bots(&self) -> phoenix_core::Result<usize> {
        self.repositories.bots.count_bots().await
    }
    async fn patch_bot(
        &self,
        id: &str,
        patch: crate::BotPatch,
        actor: &str,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.patch_bot(id, patch, actor).await
    }
    async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories
            .bots
            .heartbeat_bot(id, task_id, details)
            .await
    }
    async fn pause_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.pause_bot(id, reason, actor).await
    }
    async fn resume_bot(&self, id: &str, actor: &str) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.resume_bot(id, actor).await
    }
    async fn wake_bot(&self, id: &str, actor: &str) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.wake_bot(id, actor).await
    }
    async fn archive_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> phoenix_core::Result<crate::BotRow> {
        self.repositories.bots.archive_bot(id, reason, actor).await
    }
    async fn delete_bot(&self, id: &str, actor: &str) -> phoenix_core::Result<bool> {
        self.repositories.bots.delete_bot(id, actor).await
    }
    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::BotProfileRevisionRow>> {
        self.repositories
            .bots
            .list_bot_profile_revisions(bot_id, limit)
            .await
    }
    async fn bot_usage_totals(&self, bot_id: &str) -> phoenix_core::Result<crate::BotUsageTotals> {
        self.repositories.bots.bot_usage_totals(bot_id).await
    }
    async fn bot_inbox_unread_count(&self, bot_id: &str) -> phoenix_core::Result<u64> {
        self.repositories.bots.bot_inbox_unread_count(bot_id).await
    }
    async fn bot_events(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::WorkforceEventRow>> {
        self.repositories.bots.bot_events(bot_id, limit).await
    }
    async fn get_kill_switch(&self) -> phoenix_core::Result<crate::KillSwitchRow> {
        self.repositories.bots.get_kill_switch().await
    }
    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> phoenix_core::Result<crate::KillSwitchRow> {
        self.repositories
            .bots
            .set_kill_switch(active, reason, actor)
            .await
    }
}

#[async_trait::async_trait]
impl crate::ExpertRepository for Store {
    async fn initialize_experts(
        &self,
        defaults: &[crate::expert_repository::ExpertCatalogRow],
    ) -> phoenix_core::Result<()> {
        self.repositories.experts.initialize_experts(defaults).await
    }
    async fn list_experts(
        &self,
    ) -> phoenix_core::Result<Vec<crate::expert_repository::ExpertCatalogRow>> {
        self.repositories.experts.list_experts().await
    }
    async fn upsert_expert(
        &self,
        expert: &crate::expert_repository::ExpertCatalogRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.experts.upsert_expert(expert).await
    }
    async fn remove_expert(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.experts.remove_expert(id).await
    }
}

#[async_trait::async_trait]
impl crate::ManagedSubagentRepository for Store {
    forward_scoped_to!(managed_subagents, crate::ManagedSubagentRepository);
    async fn upsert(&self, row: &crate::ManagedSubagentRow) -> phoenix_core::Result<()> {
        self.repositories.managed_subagents.upsert(row).await
    }
    async fn get(&self, name: &str) -> phoenix_core::Result<Option<crate::ManagedSubagentRow>> {
        self.repositories.managed_subagents.get(name).await
    }
    async fn get_by_id(&self, id: &str) -> phoenix_core::Result<Option<crate::ManagedSubagentRow>> {
        self.repositories.managed_subagents.get_by_id(id).await
    }
    async fn list(&self) -> phoenix_core::Result<Vec<crate::ManagedSubagentRow>> {
        self.repositories.managed_subagents.list().await
    }
    async fn set_state(&self, name: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_state(name, state)
            .await
    }
    async fn set_state_by_id(&self, id: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_state_by_id(id, state)
            .await
    }
    async fn set_checkpoint(&self, name: &str, checkpoint: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_checkpoint(name, checkpoint)
            .await
    }
    async fn set_checkpoint_by_id(&self, id: &str, checkpoint: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_checkpoint_by_id(id, checkpoint)
            .await
    }
    async fn set_result(&self, name: &str, result: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_result(name, result)
            .await
    }
    async fn set_result_by_id(&self, id: &str, result: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .managed_subagents
            .set_result_by_id(id, result)
            .await
    }
}

#[cfg(test)]
mod tests {
    use crate::SurrealRepositories;

    /// The state route used to call an `unavailable(...)` stub, so a bot could
    /// never change state. The typed transition must carry a real lifecycle
    /// change through to the store and still refuse a terminal one.
    #[tokio::test]
    async fn a_bot_state_transition_round_trips_and_archived_is_terminal() {
        let repositories = SurrealRepositories::open_isolated(crate::LOCAL_OWNER_SCOPE)
            .await
            .expect("repositories open over one isolated external database");
        let store = repositories.store_for_owner(crate::LOCAL_OWNER_SCOPE);
        let bot = store
            .create_bot(
                "state-transition-bot",
                None,
                "generalist",
                None,
                None,
                None,
                &[],
                &[],
                &[],
                None,
                1,
                None,
                "operator",
            )
            .await
            .expect("the bot is created");
        assert_eq!(bot.state, "active");

        // Suspending is a pause flag, not a state-column change, and resuming
        // clears it - the round trip the table admits must really happen.
        let suspended = store
            .transition_bot_state(
                &bot.id,
                phoenix_core::BotState::Suspended,
                "operator",
                Some("test pause"),
            )
            .await
            .expect("active -> suspended is admitted");
        assert_eq!(suspended.paused_reason.as_deref(), Some("test pause"));
        assert!(suspended.paused_at.is_some());

        let active = store
            .transition_bot_state(&bot.id, phoenix_core::BotState::Active, "operator", None)
            .await
            .expect("suspended -> active is admitted");
        assert!(active.paused_at.is_none());

        // The store has no operation that puts a bot to sleep: the route must
        // answer that instead of claiming a transition that never happened.
        let sleeping = store
            .transition_bot_state(&bot.id, phoenix_core::BotState::Sleeping, "operator", None)
            .await;
        assert!(sleeping.is_err(), "sleeping is not expressible");

        store
            .transition_bot_state(
                &bot.id,
                phoenix_core::BotState::Archived,
                "operator",
                Some("test archive"),
            )
            .await
            .expect("active -> archived is admitted");
        let refused = store
            .transition_bot_state(&bot.id, phoenix_core::BotState::Active, "operator", None)
            .await;
        assert!(
            refused.is_err(),
            "an archived bot is terminal in the lifecycle table"
        );
    }
}
