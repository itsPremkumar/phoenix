//! The bot service: everything a bot is and everything done to one.
//!
//! The host used to hold this. A bot's profile, its lifecycle, its soul, its
//! inbox and its fleet health are the bot's business, so they live here, and
//! the host asks for them.

use crate::domain::*;
use crate::scope::{BotMemoryScope, ResolvedBotModel};
use crate::storage::BotProfileRepository;
use std::sync::Arc;

#[derive(Clone)]
pub struct BotService {
    repo: Arc<dyn BotProfileRepository>,
}

impl BotService {
    pub fn new(repo: Arc<dyn BotProfileRepository>) -> Self {
        Self { repo }
    }

    /// The repository behind the service, for the host that has to reach past
    /// it.
    pub fn repository(&self) -> Arc<dyn BotProfileRepository> {
        self.repo.clone()
    }

    // ---------------------------------------------------------------- reading

    pub async fn get_bot(&self, id_or_name: &str) -> Result<Option<BotProfile>, String> {
        self.repo.get_bot(id_or_name).await
    }

    pub async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotProfile>, String> {
        self.repo.list_bots(state, department, limit).await
    }

    pub async fn get_health_overview(&self) -> Result<FleetHealthOverview, String> {
        self.repo.get_health_overview().await
    }

    pub async fn get_capabilities(&self, id_or_name: &str) -> Result<CapabilityScope, String> {
        let bot = self
            .repo
            .get_bot(id_or_name)
            .await?
            .ok_or_else(|| "bot not found".to_string())?;
        let mcp_servers = bot.mcp_servers();
        let memory_scope = bot.memory_scope();
        Ok(CapabilityScope {
            bot: bot.name.clone(),
            bot_id: bot.id.clone(),
            capabilities: bot.capabilities.clone(),
            requested_capabilities: bot.capabilities.clone(),
            effective_capabilities: bot.capabilities.clone(),
            denied_capabilities: Vec::new(),
            demoted_capabilities: Vec::new(),
            known_capabilities: known_capabilities(),
            toolsets: bot.toolsets.clone(),
            skills: bot.skills.clone(),
            declared: DeclaredScope {
                toolsets: bot.toolsets,
                skills: bot.skills,
                mcp_servers,
                memory_scope,
                model: bot.model.clone(),
            },
            effect: "narrow".into(),
        })
    }

    pub async fn get_performance(&self, id_or_name: &str) -> Result<BotPerformance, String> {
        self.repo.get_performance(id_or_name).await
    }

    pub async fn get_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<BotInbox, String> {
        self.repo.get_inbox(bot_id, unread_only, limit).await
    }

    // ------------------------------------------------------------- the profile

    pub async fn create_bot(&self, request: NewBot) -> Result<BotProfile, String> {
        self.repo.create_bot(request).await
    }

    pub async fn patch_bot(
        &self,
        id: &str,
        patch: BotPatch,
        actor: &str,
    ) -> Result<BotProfile, String> {
        self.repo.patch_bot(id, patch, actor).await
    }

    // ------------------------------------------------------------ the lifecycle

    pub async fn pause_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BotProfile, String> {
        self.repo.pause_bot(id, reason, actor).await
    }

    pub async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotProfile, String> {
        self.repo.resume_bot(id, actor).await
    }

    pub async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotProfile, String> {
        self.repo.wake_bot(id, actor).await
    }

    pub async fn archive_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BotProfile, String> {
        self.repo.archive_bot(id, reason, actor).await
    }

    pub async fn transition_bot(
        &self,
        id: &str,
        target: BotState,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<BotProfile, String> {
        self.repo.transition_bot(id, target, reason, actor).await
    }

    pub async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> Result<BotProfile, String> {
        self.repo.heartbeat_bot(id, task_id, details).await
    }

    pub async fn list_events(&self, bot_id: &str, limit: usize) -> Result<Vec<BotEvent>, String> {
        self.repo.list_events(bot_id, limit).await
    }

    // ---------------------------------------------------------------- the soul

    pub async fn list_soul_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<ProfileRevision>, String> {
        self.repo.list_soul_revisions(bot_id, limit).await
    }

    // ------------------------------------------------------------- the switch

    pub async fn get_kill_switch(&self) -> Result<KillSwitchState, String> {
        self.repo.get_kill_switch().await
    }

    pub async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchState, String> {
        self.repo.set_kill_switch(active, reason, actor).await
    }

    // ------------------------------------------------------------- the config

    pub async fn get_model_config(
        &self,
        bot_name: &str,
    ) -> Result<Option<BotModelConfig>, String> {
        self.repo.get_model_config(bot_name).await
    }

    pub async fn set_model_config(
        &self,
        config: BotModelConfig,
    ) -> Result<BotModelConfig, String> {
        self.repo.set_model_config(config).await
    }

    pub async fn clear_model_config(&self, bot_name: &str) -> Result<bool, String> {
        self.repo.clear_model_config(bot_name).await
    }

    pub async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutine>, String> {
        self.repo.list_routines(bot_name).await
    }

    // ------------------------------------------------------------ what a bot is

    /// The model a bot runs on, decided by the one rule.
    ///
    /// The rule was written down in three places and implemented in three
    /// places. It is one place now, and this is where the host asks.
    pub async fn resolve_model(
        &self,
        bot: &BotProfile,
        request: Option<&str>,
    ) -> Result<ResolvedBotModel, String> {
        let configured = self
            .get_model_config(&bot.name)
            .await?
            .map(|config| config.model);
        let custom_agent = bot
            .custom_agent()
            .and_then(|profile| profile.get("model"))
            .and_then(|value| value.as_str());
        let mut resolved = ResolvedBotModel::resolve(
            request,
            configured.as_deref(),
            bot.model.as_deref(),
            custom_agent,
        );
        let settings = bot.custom_agent().and_then(|profile| profile.get("model_settings"));
        if let Some(settings) = settings {
            resolved.temperature = settings
                .get("temperature")
                .and_then(|value| value.as_f64())
                .map(|value| value as f32);
            resolved.max_output_tokens = settings
                .get("max_tokens")
                .and_then(|value| value.as_u64())
                .and_then(|value| u32::try_from(value).ok());
        }
        if let Some(effort) = bot
            .custom_agent()
            .and_then(|profile| profile.get("reasoning_effort"))
            .and_then(|value| value.as_str())
        {
            resolved.reasoning_effort = Some(effort.to_string());
        }
        resolved.thinking_enabled = bot
            .custom_agent()
            .and_then(|profile| profile.get("thinking_enabled"))
            .and_then(|value| value.as_bool());
        Ok(resolved)
    }

    /// The bot's view of itself, as the fleet panel shows it.
    pub async fn summary(&self, id_or_name: &str) -> Result<BotSummary, String> {
        let profile = self
            .repo
            .get_bot(id_or_name)
            .await?
            .ok_or_else(|| "bot not found".to_string())?;
        let model = self.resolve_model(&profile, None).await?;
        let memory_scope = BotMemoryScope::parse(&profile.memory_scope());
        Ok(BotSummary {
            dispatchable: profile.dispatchable,
            memory_scope: memory_scope.scope_key(&profile.id),
            model: model.model,
            model_source: model.source,
            profile,
        })
    }
}
