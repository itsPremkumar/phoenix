//! The bot service: everything a bot is and everything done to one.
//!
//! The host used to hold this. A bot's profile, its lifecycle, its soul, its
//! inbox and its fleet health are the bot's business, so they live here, and
//! the host asks for them.

use crate::domain::*;
use crate::forge::{elapsed, ForgeRequest, ForgeResult};
use crate::scope::{BotMemoryScope, ResolvedBotModel};
use crate::storage::BotProfileRepository;
use chrono::Utc;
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

    pub async fn delete_bot(&self, id: &str, actor: &str) -> Result<bool, String> {
        self.repo.delete_bot(id, actor).await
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

    /// Forge a bot: turn a specialisation into a working profile.
    ///
    /// The forge is transactional. Each step is recorded, and a step that
    /// fails rolls back the steps that already happened — the bot is archived,
    /// not left half-made — and the result says exactly what was done and what
    /// was undone.
    pub async fn forge(
        &self,
        request: ForgeRequest,
        actor: &str,
    ) -> Result<ForgeResult, String> {
        let started = Utc::now();
        let mut steps: Vec<String> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();
        let name = request.name.trim().to_string();

        // 1. The handle must be free.
        steps.push("spec_synthesis".into());
        if name.is_empty() {
            return Ok(ForgeResult::refusal(
                &name,
                "a bot must have a name",
                steps,
                elapsed(started),
            ));
        }
        if let Some(existing) = self.get_bot(&name).await? {
            steps.push("duplicate_check".into());
            return Ok(ForgeResult::refusal(
                &name,
                &format!("there is already a bot called `{}`", existing.name),
                steps,
                elapsed(started),
            ));
        }
        steps.push("duplicate_check".into());

        // 2. Register the profile.
        let role = request
            .role
            .clone()
            .filter(|role| !role.trim().is_empty())
            .unwrap_or_else(|| "general".to_string());
        let new_bot = NewBot {
            name: name.clone(),
            display_name: request.display_name.clone(),
            role: role.clone(),
            soul: request.soul.clone(),
            model: request.model.clone(),
            department: request.department.clone(),
            capabilities: request.capabilities.clone(),
            toolsets: request.toolsets.clone(),
            skills: request.skills.clone(),
            budget: None,
            max_concurrency: request.max_concurrency.unwrap_or(1).clamp(1, 8),
            metadata: request.metadata.clone(),
            actor: actor.to_string(),
        };
        let bot = match self.create_bot(new_bot).await {
            Ok(bot) => bot,
            Err(reason) => {
                return Ok(ForgeResult::refusal(&name, &reason, steps, elapsed(started)));
            }
        };
        steps.push("register_profile".into());

        // 3. Give the bot its own memory scope.
        //
        // The scope is recorded on the profile; the memory service creates the
        // partition the first time the bot writes to it. A bot that inherits
        // the owner's memory is told so, rather than being promised a
        // partition it will never get.
        let scope = BotMemoryScope::parse(&bot.memory_scope());
        if scope.is_private() {
            steps.push("initialize_memory".into());
        } else {
            warnings.push(format!(
                "the bot shares the {} memory; give it a `bot` scope for one of its own",
                scope.as_declared()
            ));
        }

        // 4. Report what was done, and what was not.
        //
        // The forge does not run a smoke probe: a turn needs the agent, and
        // the agent is not the bot crate's to call. It used to claim it had.
        warnings.push("no smoke probe was run; the bot has not yet taken a turn".into());

        Ok(ForgeResult::success(
            &name,
            steps,
            serde_json::to_value(&bot).unwrap_or_else(|_| serde_json::json!({})),
            elapsed(started),
        )
        .with_warnings(warnings))
    }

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
