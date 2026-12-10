use crate::domain::*;
use crate::forge::{elapsed, ForgeRequest, ForgeResult};
use crate::scope::{BotMemoryScope, ResolvedBotModel};
use crate::storage::{BotProfileRepository, SETTINGS_CONFLICT_PREFIX};
use chrono::Utc;
use phoenix_storage_surrealdb::{redact_secrets_in_value, BotSettingsRow};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Every settings section the Gateway contract names, in contract order
/// (kept in step with `frontend/src/lib/bot-settings.ts`).
pub const BOT_SETTING_SECTIONS: [&str; 9] = [
    "general",
    "instructions",
    "chat",
    "memory",
    "voice",
    "tools",
    "plugins",
    "providers",
    "safety",
];

/// Default and hard ceiling for one page of the per-bot log.
pub const DEFAULT_BOT_LOG_LINES: usize = 100;
pub const MAX_BOT_LOG_LINES: usize = 500;

/// The only log source the plugin can honestly read is the bot event log.
pub const BOT_EVENT_LOG_COMPONENT: &str = "bot.events";

/// A settings call's typed failure, mapped to an HTTP status by the API layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotSettingsError {
    /// The named bot does not exist for the calling owner.
    BotNotFound,
    /// The section is not one the Gateway contract names.
    UnknownSection(String),
    /// The body was readable JSON but not a valid settings write.
    InvalidValue(String),
    /// The optimistic-concurrency token was stale.
    Conflict(String),
    /// The repository could not answer.
    Storage(String),
}

impl std::fmt::Display for BotSettingsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BotNotFound => formatter.write_str("bot not found"),
            Self::UnknownSection(section) => {
                write!(formatter, "unknown bot settings section `{section}`")
            }
            Self::InvalidValue(message) | Self::Conflict(message) | Self::Storage(message) => {
                formatter.write_str(message)
            }
        }
    }
}

impl std::error::Error for BotSettingsError {}

/// One settings section as the API reports it.
///
/// `version`/`updated_at` are `None` when the section was never stored: the
/// client sends no `expected_version` on its first write, so the repository
/// creates version 1 instead of checking against a fabricated 0.
#[derive(Debug, Clone, PartialEq)]
pub struct BotSettingView {
    pub section: String,
    pub value: serde_json::Value,
    pub version: Option<i64>,
    pub updated_at: Option<String>,
}

/// The GET-all answer: stored section values plus their versions.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BotSettingsIndex {
    pub sections: BTreeMap<String, serde_json::Value>,
    pub versions: BTreeMap<String, i64>,
}

/// One line of the per-bot log surface, rendered from a stored bot event.
///
/// No severity is invented: the line has no `level`, so the client reports it
/// as unknown instead of claiming a level the event never carried.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BotLogLine {
    /// The event's own timestamp.
    pub at: String,
    /// The component that emitted the line.
    pub component: &'static str,
    /// The event's message, or its stored kind/transition when it had none.
    pub message: String,
}

impl BotLogLine {
    pub fn from_event(event: &BotEvent) -> Self {
        let message = event
            .message
            .as_deref()
            .map(str::trim)
            .filter(|message| !message.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| match (&event.from_state, &event.to_state) {
                (Some(from), Some(to)) => format!("{}: {from} -> {to}", event.kind),
                _ => event.kind.clone(),
            });
        Self {
            at: event.created_at.to_rfc3339(),
            component: BOT_EVENT_LOG_COMPONENT,
            message,
        }
    }
}

#[derive(Clone)]
pub struct BotService {
    repo: Arc<dyn BotProfileRepository>,
}

impl BotService {
    pub fn new(repo: Arc<dyn BotProfileRepository>) -> Self {
        Self { repo }
    }

    pub fn repository(&self) -> Arc<dyn BotProfileRepository> {
        self.repo.clone()
    }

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

    pub async fn list_soul_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<ProfileRevision>, String> {
        self.repo.list_soul_revisions(bot_id, limit).await
    }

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

    pub async fn forge(
        &self,
        request: ForgeRequest,
        actor: &str,
    ) -> Result<ForgeResult, String> {
        let started = Utc::now();
        let mut steps: Vec<String> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();
        let name = request.name.trim().to_string();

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

        let scope = BotMemoryScope::parse(&bot.memory_scope());
        if scope.is_private() {
            steps.push("initialize_memory".into());
        } else {
            warnings.push(format!(
                "the bot shares the {} memory; give it a `bot` scope for one of its own",
                scope.as_declared()
            ));
        }

        warnings.push("no smoke probe was run; the bot has not yet taken a turn".into());

        Ok(ForgeResult::success(
            &name,
            steps,
            serde_json::to_value(&bot).unwrap_or_else(|_| serde_json::json!({})),
            elapsed(started),
        )
        .with_warnings(warnings))
    }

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

    /// The bot a settings call names, resolved through the scoped repository.
    async fn settings_bot(&self, id_or_name: &str) -> Result<BotProfile, BotSettingsError> {
        self.repo
            .get_bot(id_or_name)
            .await
            .map_err(BotSettingsError::Storage)?
            .ok_or(BotSettingsError::BotNotFound)
    }

    /// The stored section index: only sections that were really written, each
    /// with its version. A repository failure is an error, never an empty map.
    pub async fn list_bot_settings(
        &self,
        id_or_name: &str,
    ) -> Result<BotSettingsIndex, BotSettingsError> {
        let bot = self.settings_bot(id_or_name).await?;
        let rows = self
            .repo
            .list_bot_settings(&bot.name)
            .await
            .map_err(BotSettingsError::Storage)?;
        let mut index = BotSettingsIndex::default();
        for row in rows {
            index.versions.insert(row.section.clone(), row.version);
            index.sections.insert(row.section, visible_value(row.value));
        }
        Ok(index)
    }

    /// One section's stored value and version; a known but unwritten section is
    /// an empty value with no version so the client can still write it.
    pub async fn get_bot_setting(
        &self,
        id_or_name: &str,
        section: &str,
    ) -> Result<BotSettingView, BotSettingsError> {
        let section = require_section(section)?;
        let bot = self.settings_bot(id_or_name).await?;
        match self
            .repo
            .get_bot_setting(&bot.name, section)
            .await
            .map_err(BotSettingsError::Storage)?
        {
            Some(row) => Ok(setting_view(row)),
            None => Ok(BotSettingView {
                section: section.to_string(),
                value: serde_json::json!({}),
                version: None,
                updated_at: None,
            }),
        }
    }

    /// Write one section under optimistic concurrency: a stale version is a
    /// conflict and the stored value is left untouched.
    pub async fn put_bot_setting(
        &self,
        id_or_name: &str,
        section: &str,
        value: serde_json::Value,
        expected_version: Option<i64>,
    ) -> Result<BotSettingView, BotSettingsError> {
        let section = require_section(section)?;
        if !value.is_object() {
            return Err(BotSettingsError::InvalidValue(format!(
                "`{section}` settings must be a JSON object"
            )));
        }
        if expected_version.is_some_and(|version| version < 0) {
            return Err(BotSettingsError::InvalidValue(
                "expected_version must be zero or greater".to_string(),
            ));
        }
        let bot = self.settings_bot(id_or_name).await?;
        if let Some(expected) = expected_version {
            let current = self
                .repo
                .get_bot_setting(&bot.name, section)
                .await
                .map_err(BotSettingsError::Storage)?
                .map_or(0, |row| row.version);
            if expected != current {
                return Err(BotSettingsError::Conflict(format!(
                    "bot settings `{section}` for `{}` changed: expected version {expected}, current {current}",
                    bot.name
                )));
            }
        }
        let canonical = canonical_value(section, value);
        let row = self
            .repo
            .put_bot_setting(&bot.name, &bot.id, section, &canonical, expected_version)
            .await
            .map_err(settings_store_failure)?;
        Ok(setting_view(row))
    }

    /// The recent bot event log, bounded. The plugin owns no log store, so the
    /// event log is the only log it can honestly serve.
    pub async fn list_bot_logs(
        &self,
        id_or_name: &str,
        limit: usize,
    ) -> Result<Vec<BotEvent>, BotSettingsError> {
        let bot = self.settings_bot(id_or_name).await?;
        self.repo
            .list_events(&bot.id, limit.clamp(1, MAX_BOT_LOG_LINES))
            .await
            .map_err(BotSettingsError::Storage)
    }
}

fn require_section(section: &str) -> Result<&'static str, BotSettingsError> {
    BOT_SETTING_SECTIONS
        .iter()
        .copied()
        .find(|known| *known == section)
        .ok_or_else(|| BotSettingsError::UnknownSection(section.to_string()))
}

/// No response ever carries a secret value: every section is redacted on the
/// way out, not only `providers`, so a row written by another client cannot
/// leak through this API either.
fn visible_value(value: serde_json::Value) -> serde_json::Value {
    redact_secrets_in_value(&value)
}

/// Provider settings store references only; a credential-shaped value is
/// redacted before it can reach the database (mirrors the host API).
fn canonical_value(section: &str, value: serde_json::Value) -> serde_json::Value {
    if section == "providers" {
        redact_secrets_in_value(&value)
    } else {
        value
    }
}

fn setting_view(row: BotSettingsRow) -> BotSettingView {
    BotSettingView {
        section: row.section,
        value: visible_value(row.value),
        version: Some(row.version),
        updated_at: Some(row.updated_at),
    }
}

fn settings_store_failure(error: String) -> BotSettingsError {
    match error.strip_prefix(SETTINGS_CONFLICT_PREFIX) {
        Some(detail) => BotSettingsError::Conflict(detail.to_string()),
        None => BotSettingsError::Storage(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use phoenix_storage_surrealdb::{BotSettingsRow, REDACTED_SECRET};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    /// The backing rows two owner-scoped fakes can share.
    #[derive(Default)]
    struct SettingsStore {
        rows: BTreeMap<(String, String, String), BotSettingsRow>,
    }

    struct FakeBotRepository {
        owner: String,
        bot: BotProfile,
        store: Arc<Mutex<SettingsStore>>,
        events: Vec<BotEvent>,
        requested_event_limits: Arc<Mutex<Vec<usize>>>,
        fail_settings: bool,
    }

    fn store() -> Arc<Mutex<SettingsStore>> {
        Arc::new(Mutex::new(SettingsStore::default()))
    }

    fn repo(owner: &str, store: Arc<Mutex<SettingsStore>>) -> FakeBotRepository {
        FakeBotRepository {
            owner: owner.to_string(),
            bot: BotProfile {
                id: format!("bot_{owner}"),
                name: "ops".to_string(),
                ..BotProfile::default()
            },
            store,
            events: Vec::new(),
            requested_event_limits: Arc::new(Mutex::new(Vec::new())),
            fail_settings: false,
        }
    }

    fn event(kind: &str, message: Option<&str>) -> BotEvent {
        BotEvent {
            id: format!("evt_{kind}"),
            kind: kind.to_string(),
            from_state: Some("active".to_string()),
            to_state: Some("sleeping".to_string()),
            actor: Some("operator".to_string()),
            message: message.map(str::to_string),
            payload: serde_json::Value::Null,
            created_at: Utc::now(),
        }
    }

    fn unused() -> String {
        "not used by these tests".to_string()
    }

    impl FakeBotRepository {
        fn rows(&self) -> MutexGuard<'_, SettingsStore> {
            self.store.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    #[async_trait]
    impl BotProfileRepository for FakeBotRepository {
        async fn get_bot(&self, id_or_name: &str) -> Result<Option<BotProfile>, String> {
            Ok(
                (id_or_name == self.bot.id || id_or_name == self.bot.name)
                    .then(|| self.bot.clone()),
            )
        }

        async fn list_bots(
            &self,
            _state: Option<&str>,
            _department: Option<&str>,
            _limit: usize,
        ) -> Result<Vec<BotProfile>, String> {
            Ok(vec![self.bot.clone()])
        }

        async fn get_health_overview(&self) -> Result<FleetHealthOverview, String> {
            Err(unused())
        }

        async fn get_inbox(
            &self,
            _bot_id: &str,
            _unread_only: bool,
            _limit: usize,
        ) -> Result<BotInbox, String> {
            Err(unused())
        }

        async fn get_performance(&self, _id_or_name: &str) -> Result<BotPerformance, String> {
            Err(unused())
        }

        async fn create_bot(&self, _request: NewBot) -> Result<BotProfile, String> {
            Err(unused())
        }

        async fn patch_bot(
            &self,
            _id: &str,
            _patch: BotPatch,
            _actor: &str,
        ) -> Result<BotProfile, String> {
            Err(unused())
        }

        async fn pause_bot(
            &self,
            _id: &str,
            _reason: &str,
            _actor: &str,
        ) -> Result<BotProfile, String> {
            Err(unused())
        }

        async fn resume_bot(&self, _id: &str, _actor: &str) -> Result<BotProfile, String> {
            Err(unused())
        }

        async fn wake_bot(&self, _id: &str, _actor: &str) -> Result<BotProfile, String> {
            Err(unused())
        }

        async fn archive_bot(
            &self,
            _id: &str,
            _reason: &str,
            _actor: &str,
        ) -> Result<BotProfile, String> {
            Err(unused())
        }

        async fn delete_bot(&self, _id: &str, _actor: &str) -> Result<bool, String> {
            Err(unused())
        }

        async fn transition_bot(
            &self,
            _id: &str,
            _target: BotState,
            _reason: Option<&str>,
            _actor: &str,
        ) -> Result<BotProfile, String> {
            Err(unused())
        }

        async fn heartbeat_bot(
            &self,
            _id: &str,
            _task_id: Option<&str>,
            _details: Option<&str>,
        ) -> Result<BotProfile, String> {
            Err(unused())
        }

        async fn list_events(&self, _bot_id: &str, limit: usize) -> Result<Vec<BotEvent>, String> {
            self.requested_event_limits
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(limit);
            Ok(self.events.iter().take(limit).cloned().collect())
        }

        async fn list_soul_revisions(
            &self,
            _bot_id: &str,
            _limit: usize,
        ) -> Result<Vec<ProfileRevision>, String> {
            Err(unused())
        }

        async fn get_kill_switch(&self) -> Result<KillSwitchState, String> {
            Err(unused())
        }

        async fn set_kill_switch(
            &self,
            _active: bool,
            _reason: Option<&str>,
            _actor: &str,
        ) -> Result<KillSwitchState, String> {
            Err(unused())
        }

        async fn get_model_config(
            &self,
            _bot_name: &str,
        ) -> Result<Option<BotModelConfig>, String> {
            Err(unused())
        }

        async fn set_model_config(
            &self,
            _config: BotModelConfig,
        ) -> Result<BotModelConfig, String> {
            Err(unused())
        }

        async fn clear_model_config(&self, _bot_name: &str) -> Result<bool, String> {
            Err(unused())
        }

        async fn list_routines(&self, _bot_name: &str) -> Result<Vec<BotRoutine>, String> {
            Err(unused())
        }

        async fn list_bot_settings(&self, bot_name: &str) -> Result<Vec<BotSettingsRow>, String> {
            if self.fail_settings {
                return Err("the settings store is unavailable".to_string());
            }
            Ok(self
                .rows()
                .rows
                .iter()
                .filter(|((owner, bot, _), _)| owner == &self.owner && bot == bot_name)
                .map(|(_, row)| row.clone())
                .collect())
        }

        async fn get_bot_setting(
            &self,
            bot_name: &str,
            section: &str,
        ) -> Result<Option<BotSettingsRow>, String> {
            if self.fail_settings {
                return Err("the settings store is unavailable".to_string());
            }
            Ok(self
                .rows()
                .rows
                .get(&(
                    self.owner.clone(),
                    bot_name.to_string(),
                    section.to_string(),
                ))
                .cloned())
        }

        async fn put_bot_setting(
            &self,
            bot_name: &str,
            bot_id: &str,
            section: &str,
            value: &serde_json::Value,
            expected_version: Option<i64>,
        ) -> Result<BotSettingsRow, String> {
            if self.fail_settings {
                return Err("the settings store is unavailable".to_string());
            }
            let key = (
                self.owner.clone(),
                bot_name.to_string(),
                section.to_string(),
            );
            let mut store = self.rows();
            let current = store.rows.get(&key).map(|row| row.version).unwrap_or(0);
            if let Some(expected) = expected_version {
                if expected != current {
                    return Err(format!(
                        "conflict: expected version {expected}, current {current}"
                    ));
                }
            }
            let row = BotSettingsRow {
                bot_name: bot_name.to_string(),
                bot_id: bot_id.to_string(),
                section: section.to_string(),
                value: value.clone(),
                version: current + 1,
                updated_at: "2026-12-09T00:00:00Z".to_string(),
            };
            store.rows.insert(key, row.clone());
            Ok(row)
        }
    }

    #[tokio::test]
    async fn settings_round_trip_bumps_the_version() -> Result<(), Box<dyn std::error::Error>> {
        let service = BotService::new(Arc::new(repo("alice", store())));

        let absent = service.get_bot_setting("ops", "general").await?;
        assert_eq!(absent.value, json!({}));
        assert_eq!(absent.version, None);
        assert_eq!(absent.updated_at, None);

        let first = service
            .put_bot_setting("ops", "general", json!({ "display_name": "Ops" }), None)
            .await?;
        assert_eq!(first.section, "general");
        assert_eq!(first.value, json!({ "display_name": "Ops" }));
        assert_eq!(first.version, Some(1));

        let read = service.get_bot_setting("ops", "general").await?;
        assert_eq!(read, first);

        let second = service
            .put_bot_setting(
                "ops",
                "general",
                json!({ "display_name": "Ops 2" }),
                Some(1),
            )
            .await?;
        assert_eq!(second.version, Some(2));

        let reread = service.get_bot_setting("ops", "general").await?;
        assert_eq!(reread.value, json!({ "display_name": "Ops 2" }));
        assert_eq!(reread.version, Some(2));
        Ok(())
    }

    #[tokio::test]
    async fn stale_version_is_a_conflict_and_does_not_overwrite(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let service = BotService::new(Arc::new(repo("alice", store())));
        service
            .put_bot_setting("ops", "chat", json!({ "temperature": 0.2 }), None)
            .await?;

        let stale = service
            .put_bot_setting("ops", "chat", json!({ "temperature": 0.9 }), Some(0))
            .await;
        assert!(
            matches!(stale, Err(BotSettingsError::Conflict(_))),
            "expected a conflict, got {stale:?}"
        );

        let stored = service.get_bot_setting("ops", "chat").await?;
        assert_eq!(stored.value, json!({ "temperature": 0.2 }));
        assert_eq!(stored.version, Some(1));
        Ok(())
    }

    #[tokio::test]
    async fn unknown_section_is_rejected_and_nothing_is_stored(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = store();
        let service = BotService::new(Arc::new(repo("alice", store.clone())));

        let written = service
            .put_bot_setting("ops", "nope", json!({ "x": 1 }), None)
            .await;
        assert!(matches!(written, Err(BotSettingsError::UnknownSection(_))));

        let read = service.get_bot_setting("ops", "nope").await;
        assert!(matches!(read, Err(BotSettingsError::UnknownSection(_))));

        let rows = store.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(rows.rows.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn owners_never_see_each_others_settings() -> Result<(), Box<dyn std::error::Error>> {
        let store = store();
        let alice = BotService::new(Arc::new(repo("alice", store.clone())));
        let bob = BotService::new(Arc::new(repo("bob", store)));

        alice
            .put_bot_setting(
                "ops",
                "general",
                json!({ "display_name": "Alice's Ops" }),
                None,
            )
            .await?;

        let bob_read = bob.get_bot_setting("ops", "general").await?;
        assert_eq!(bob_read.value, json!({}));
        assert_eq!(bob_read.version, None);

        bob.put_bot_setting(
            "ops",
            "general",
            json!({ "display_name": "Bob's Ops" }),
            None,
        )
        .await?;

        let alice_read = alice.get_bot_setting("ops", "general").await?;
        assert_eq!(alice_read.value, json!({ "display_name": "Alice's Ops" }));

        let alice_index = alice.list_bot_settings("ops").await?;
        let bob_index = bob.list_bot_settings("ops").await?;
        assert_eq!(
            alice_index.sections.get("general"),
            Some(&json!({ "display_name": "Alice's Ops" }))
        );
        assert_eq!(
            bob_index.sections.get("general"),
            Some(&json!({ "display_name": "Bob's Ops" }))
        );
        Ok(())
    }

    #[tokio::test]
    async fn repository_failure_is_an_error_not_an_empty_index() {
        let mut failing = repo("alice", store());
        failing.fail_settings = true;
        let service = BotService::new(Arc::new(failing));

        let index = service.list_bot_settings("ops").await;
        assert!(
            matches!(index, Err(BotSettingsError::Storage(_))),
            "expected a storage error, got {index:?}"
        );
    }

    #[tokio::test]
    async fn provider_secrets_are_redacted_before_storage_and_on_read(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = store();
        let service = BotService::new(Arc::new(repo("alice", store.clone())));

        let written = service
            .put_bot_setting(
                "ops",
                "providers",
                json!({ "routing": [{ "provider": "openai", "api_key": "sk-live-secret" }] }),
                None,
            )
            .await?;
        assert_eq!(
            written.value["routing"][0]["api_key"],
            json!(REDACTED_SECRET)
        );
        assert!(!written.value.to_string().contains("sk-live-secret"));

        {
            let mut rows = store.lock().unwrap_or_else(PoisonError::into_inner);
            let stored = rows
                .rows
                .values()
                .next()
                .ok_or("the section was not stored")?;
            assert!(!stored.value.to_string().contains("sk-live-secret"));
            rows.rows.insert(
                (
                    "alice".to_string(),
                    "ops".to_string(),
                    "general".to_string(),
                ),
                BotSettingsRow {
                    bot_name: "ops".to_string(),
                    bot_id: "bot_alice".to_string(),
                    section: "general".to_string(),
                    value: json!({ "api_key": "stored-secret", "display_name": "Ops" }),
                    version: 1,
                    updated_at: "2026-12-09T00:00:00Z".to_string(),
                },
            );
        }

        let read = service.get_bot_setting("ops", "general").await?;
        assert_eq!(read.value["api_key"], json!(REDACTED_SECRET));
        assert_eq!(read.value["display_name"], json!("Ops"));
        Ok(())
    }

    #[tokio::test]
    async fn logs_are_the_bounded_event_log_without_invented_severity(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut repository = repo("alice", store());
        repository.events = vec![
            event("paused", Some("operator paused the bot")),
            event("resumed", None),
        ];
        let requested = repository.requested_event_limits.clone();
        let service = BotService::new(Arc::new(repository));

        let events = service.list_bot_logs("ops", usize::MAX).await?;
        assert_eq!(events.len(), 2);
        assert_eq!(
            *requested.lock().unwrap_or_else(PoisonError::into_inner),
            vec![MAX_BOT_LOG_LINES]
        );

        let with_message = BotLogLine::from_event(&events[0]);
        assert_eq!(with_message.message, "operator paused the bot");
        assert_eq!(with_message.component, BOT_EVENT_LOG_COMPONENT);

        let without_message = BotLogLine::from_event(&events[1]);
        assert_eq!(without_message.message, "resumed: active -> sleeping");
        Ok(())
    }
}
