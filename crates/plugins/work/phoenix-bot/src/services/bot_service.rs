use crate::domain::*;
use crate::forge::{elapsed, ForgeRequest, ForgeResult};
use crate::scope::{BotMemoryScope, ResolvedBotModel};
use crate::storage::{BotProfileRepository, SETTINGS_CONFLICT_PREFIX};
use chrono::Utc;
use phoenix_storage_surrealdb::{
    redact_secrets_in_value, BotRosterRow, BotRoutineRow, BotSectionRow, BotSettingsRow,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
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
/// No severity is invented: the line has no `level` field at all (stored
/// events carry none), so the client reports it as unknown instead of
/// claiming a level guessed from the event `kind`. `component` is the
/// constant [`BOT_EVENT_LOG_COMPONENT`] because the event log is the only
/// source these lines can honestly claim, and `at` is the event's own
/// RFC3339 timestamp.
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

/// How many bots one roster read considers: the roster is a workspace
/// overview of the whole fleet, not one page of it.
const ROSTER_BOT_LIMIT: usize = 1000;

/// Stable failure texts the API layer maps to HTTP statuses.
pub const ROSTER_BOT_NOT_FOUND: &str = "bot not found";
pub const ROSTER_SECTION_NOT_FOUND: &str = "section not found";
pub const ROSTER_SECTION_NAME_BLANK: &str = "the section name must not be blank";
pub const ROSTER_SECTION_NAME_TAKEN: &str = "a section with that name already exists";

/// One agent's roster presentation state, as the API reports it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RosterAgent {
    pub name: String,
    pub section_id: Option<String>,
    pub hidden: bool,
    pub pinned: bool,
    pub sort_order: i64,
    pub is_default: bool,
}

impl RosterAgent {
    pub fn from_row(row: &BotRosterRow) -> Self {
        Self {
            name: row.bot_name.clone(),
            section_id: row.section_id.clone(),
            hidden: row.hidden,
            pinned: row.pinned,
            sort_order: row.sort_order,
            is_default: row.is_default,
        }
    }
}

/// One section as the API reports it; the stored timestamps stay internal.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SectionView {
    pub id: String,
    pub name: String,
    pub sort_order: i64,
}

impl From<BotSectionRow> for SectionView {
    fn from(row: BotSectionRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            sort_order: row.sort_order,
        }
    }
}

/// `GET /roster`: every known bot with its roster state, plus the sections.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RosterSnapshot {
    pub agents: Vec<RosterAgent>,
    pub sections: Vec<SectionView>,
    pub hidden_count: usize,
    pub read_at: String,
}

/// One PATCH roster body. Every field is optional; `section_id` distinguishes
/// "absent" from "set to null" so a bot can also be moved out of a section.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RosterPatch {
    #[serde(default, deserialize_with = "deserialize_present")]
    pub section_id: Option<Option<String>>,
    #[serde(default)]
    pub hidden: Option<bool>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub sort_order: Option<i64>,
    #[serde(default)]
    pub is_default: Option<bool>,
}

/// Deserialize a present field as `Some(value)` while serde's own default
/// keeps an absent field at `None`; a JSON `null` therefore becomes
/// `Some(None)`.
fn deserialize_present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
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

    /// A view of this service bound to one owner scope.
    ///
    /// The scoping is the repository's: every bot, settings, roster and inbox
    /// operation then filters by that owner, so a service resolved for one
    /// caller can never read or write another owner's bot.
    pub fn scoped_to(&self, owner_id: &str) -> Self {
        Self::new(self.repo.scoped_to(owner_id))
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
            // Nothing measured the grant in this build, so it stays empty:
            // echoing the declaration here would read as "all granted".
            capabilities: Vec::new(),
            // The declaration is the request, never evidence of a grant.
            requested_capabilities: bot.capabilities.clone(),
            // No live ceiling is reachable from this plugin, so the effective
            // grant is not measured: `None` rather than a copy of the request
            // that would read as "every requested capability was admitted".
            effective_capabilities: None,
            denied_capabilities: None,
            demoted_capabilities: None,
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
            effect: "not_measured".into(),
        })
    }

    pub async fn get_performance(&self, id_or_name: &str) -> Result<BotPerformance, String> {
        self.repo.get_performance(id_or_name).await
    }

    pub async fn get_inbox(
        &self,
        id_or_name: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<BotInbox, String> {
        // The message and unread stores are keyed by the durable bot id, while
        // the route accepts a name or an id like its sibling routes: resolve
        // first, and let an unknown bot be a "not found" the handler maps to
        // 404 instead of a 500 from the message store.
        let bot = self
            .repo
            .get_bot(id_or_name)
            .await?
            .ok_or_else(|| format!("bot not found: {id_or_name}"))?;
        self.repo.get_inbox(&bot.id, unread_only, limit).await
    }

    pub async fn create_bot(&self, mut request: NewBot) -> Result<BotProfile, String> {
        // Persist the memory scope declaration at creation: a bot that names
        // none is private to itself (`bot:<id>`), never silently sharing the
        // operator's workspace memory with every other bot.
        let (metadata, _added) =
            crate::scope::memory::with_persisted_memory_scope(request.metadata.take());
        request.metadata = metadata;
        self.repo.create_bot(request).await
    }

    pub async fn patch_bot(
        &self,
        id: &str,
        patch: BotPatch,
        actor: &str,
    ) -> Result<BotProfile, String> {
        validate_bot_patch(&patch)?;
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

    /// The bot a model-config call names, resolved to its canonical name: the
    /// model stores are keyed by name, so an id must never be written as a
    /// different row than the one the UI reads.
    async fn model_config_bot(&self, id_or_name: &str) -> Result<BotProfile, String> {
        self.repo
            .get_bot(id_or_name)
            .await?
            .ok_or_else(|| format!("bot not found: {id_or_name}"))
    }

    pub async fn get_model_config(
        &self,
        id_or_name: &str,
    ) -> Result<Option<BotModelConfig>, String> {
        let bot = self.model_config_bot(id_or_name).await?;
        self.repo.get_model_config(&bot.name).await
    }

    pub async fn set_model_config(
        &self,
        mut config: BotModelConfig,
    ) -> Result<BotModelConfig, String> {
        let bot = self.model_config_bot(&config.bot_name).await?;
        config.bot_name = bot.name;
        self.repo.set_model_config(config).await
    }

    pub async fn clear_model_config(&self, id_or_name: &str) -> Result<bool, String> {
        let bot = self.model_config_bot(id_or_name).await?;
        self.repo.clear_model_config(&bot.name).await
    }

    pub async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutine>, String> {
        self.repo.list_routines(bot_name).await
    }

    /// Create one routine for a bot from the agent surface. `name` is the
    /// routine's stable key per bot, so a duplicate is refused instead of
    /// replaced; `trigger` is stored verbatim for the routine consumer.
    pub async fn create_routine(
        &self,
        bot_name: &str,
        name: &str,
        steps: Vec<String>,
        trigger: serde_json::Value,
    ) -> Result<BotRoutine, String> {
        let bot_name = bot_name.trim();
        if bot_name.is_empty() {
            return Err("bot_id is required to create a routine".into());
        }
        let name = name.trim();
        if name.is_empty() || name.len() > 128 {
            return Err("routine name must contain 1-128 bytes".into());
        }
        let steps: Vec<String> = steps
            .into_iter()
            .map(|step| step.trim().to_string())
            .filter(|step| !step.is_empty())
            .collect();
        if steps.is_empty() {
            return Err("a routine needs at least one non-empty step".into());
        }
        if !trigger.is_object() {
            return Err("trigger must be a JSON object describing the schedule".into());
        }
        if self
            .repo
            .list_routines(bot_name)
            .await?
            .iter()
            .any(|routine| routine.name == name)
        {
            return Err(format!(
                "routine '{name}' already exists for bot '{bot_name}'"
            ));
        }
        let row = BotRoutineRow {
            id: format!("brtn_{}", phoenix_core::MemoryId::new().simple()),
            bot_name: bot_name.to_string(),
            name: name.to_string(),
            steps: serde_json::to_string(&steps).map_err(|error| error.to_string())?,
            trigger: trigger.to_string(),
            state: "active".into(),
            runs: 0,
            created_at: Utc::now().to_rfc3339(),
            updated_at: None,
        };
        self.repo.insert_routine(row).await
    }

    pub async fn forge(&self, request: ForgeRequest, actor: &str) -> Result<ForgeResult, String> {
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

        // A template is a starter role, not decoration: the create route
        // forwards the catalog slug, so it selects the role (and its preset's
        // display name) instead of being dropped. An explicit role wins.
        let template = request
            .template
            .as_deref()
            .map(str::trim)
            .filter(|template| !template.is_empty());
        let preset = template.map(crate::presets::get_role_preset);
        let role = request
            .role
            .clone()
            .filter(|role| !role.trim().is_empty())
            .or_else(|| template.map(str::to_string))
            .unwrap_or_else(|| "general".to_string());
        let display_name = request
            .display_name
            .clone()
            .or_else(|| preset.map(|preset| preset.display_name.to_string()));
        let new_bot = NewBot {
            name: name.clone(),
            display_name,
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
                return Ok(ForgeResult::refusal(
                    &name,
                    &reason,
                    steps,
                    elapsed(started),
                ));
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
            .repo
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
        let settings = bot
            .custom_agent()
            .and_then(|profile| profile.get("model_settings"));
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

    /// The recent bot event log, bounded and newest-first (the repository
    /// order, matching `/events`). The plugin owns no log store, so the
    /// event log is the only log it can honestly serve. The bot is resolved
    /// through the owner-scoped repository first, so another caller's bot
    /// answers `BotNotFound` exactly like an unknown one.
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

    /// The whole agent roster: every bot the service lists, joined with its
    /// stored roster row (defaults when there is none) plus the sections.
    /// Any repository failure is an error, never a partial or empty roster.
    pub async fn list_roster(&self) -> Result<RosterSnapshot, String> {
        let bots = self.list_bots(None, None, ROSTER_BOT_LIMIT).await?;
        let rows: BTreeMap<String, BotRosterRow> = self
            .repo
            .list_roster()
            .await?
            .into_iter()
            .map(|row| (row.bot_name.clone(), row))
            .collect();
        let sections = self.list_sections().await?;
        let mut agents: Vec<RosterAgent> = bots
            .iter()
            .map(|bot| match rows.get(&bot.name) {
                Some(row) => RosterAgent::from_row(row),
                None => RosterAgent {
                    name: bot.name.clone(),
                    section_id: None,
                    hidden: false,
                    pinned: false,
                    sort_order: 0,
                    is_default: false,
                },
            })
            .collect();
        agents.sort_by(|left, right| {
            right
                .pinned
                .cmp(&left.pinned)
                .then(left.sort_order.cmp(&right.sort_order))
                .then(left.name.cmp(&right.name))
        });
        let hidden_count = agents.iter().filter(|agent| agent.hidden).count();
        Ok(RosterSnapshot {
            agents,
            sections: sections.into_iter().map(SectionView::from).collect(),
            hidden_count,
            read_at: Utc::now().to_rfc3339(),
        })
    }

    /// Apply one partial roster update. Fields the patch omits keep their
    /// stored value; `is_default: true` goes through the repository's atomic
    /// default switch so exactly one default remains.
    pub async fn patch_roster(
        &self,
        bot: &str,
        patch: RosterPatch,
    ) -> Result<BotRosterRow, String> {
        let bot = self
            .repo
            .get_bot(bot)
            .await?
            .ok_or_else(|| ROSTER_BOT_NOT_FOUND.to_string())?;
        if let Some(Some(section_id)) = &patch.section_id {
            let sections = self.repo.list_sections().await?;
            if !sections.iter().any(|section| &section.id == section_id) {
                return Err(ROSTER_SECTION_NOT_FOUND.to_string());
            }
        }
        let mut row = match self.repo.get_roster(&bot.name).await? {
            Some(row) => row,
            None => default_roster_row(&bot.name),
        };
        if let Some(section_id) = patch.section_id {
            row.section_id = section_id;
        }
        if let Some(hidden) = patch.hidden {
            row.hidden = hidden;
        }
        if let Some(pinned) = patch.pinned {
            row.pinned = pinned;
        }
        if let Some(sort_order) = patch.sort_order {
            row.sort_order = sort_order;
        }
        if patch.is_default == Some(false) {
            row.is_default = false;
        }
        row.updated_at = Utc::now().to_rfc3339();
        self.repo.upsert_roster(&row).await?;
        if patch.is_default == Some(true) {
            self.repo.set_default_roster(&bot.name).await?;
            return self.repo.get_roster(&bot.name).await?.ok_or_else(|| {
                format!(
                    "the roster row for `{}` disappeared after it was made default",
                    bot.name
                )
            });
        }
        Ok(row)
    }

    /// Every section for the calling owner, ordered by sort order.
    pub async fn list_sections(&self) -> Result<Vec<BotSectionRow>, String> {
        self.repo.list_sections().await
    }

    /// Create a section. The name is the storage identity, so an existing name
    /// is returned unchanged instead of being silently re-keyed.
    pub async fn create_section(&self, name: &str) -> Result<BotSectionRow, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ROSTER_SECTION_NAME_BLANK.to_string());
        }
        let sections = self.repo.list_sections().await?;
        if let Some(existing) = sections.iter().find(|section| section.name == name) {
            return Ok(existing.clone());
        }
        let now = Utc::now().to_rfc3339();
        let row = BotSectionRow {
            id: new_section_id(),
            name: name.to_string(),
            sort_order: next_section_sort_order(&sections),
            created_at: now.clone(),
            updated_at: now,
        };
        self.repo.upsert_section(&row).await?;
        Ok(row)
    }

    /// Rename and/or reorder one section. Sections are keyed by name in
    /// storage, so a rename removes the old row first and keeps the same
    /// section id for roster references.
    pub async fn update_section(
        &self,
        id: &str,
        name: Option<&str>,
        sort_order: Option<i64>,
    ) -> Result<BotSectionRow, String> {
        let sections = self.repo.list_sections().await?;
        let current = sections
            .iter()
            .find(|section| section.id == id)
            .cloned()
            .ok_or_else(|| ROSTER_SECTION_NOT_FOUND.to_string())?;
        let mut next = current.clone();
        if let Some(name) = name {
            let name = name.trim();
            if name.is_empty() {
                return Err(ROSTER_SECTION_NAME_BLANK.to_string());
            }
            if sections
                .iter()
                .any(|section| section.id != id && section.name == name)
            {
                return Err(ROSTER_SECTION_NAME_TAKEN.to_string());
            }
            next.name = name.to_string();
        }
        if let Some(sort_order) = sort_order {
            next.sort_order = sort_order;
        }
        next.updated_at = Utc::now().to_rfc3339();
        if next.name == current.name {
            self.repo.upsert_section(&next).await?;
            return Ok(next);
        }
        self.repo.delete_section(&current.id).await?;
        if let Err(error) = self.repo.upsert_section(&next).await {
            return match self.repo.upsert_section(&current).await {
                Ok(()) => Err(error),
                Err(restore_error) => Err(format!(
                    "{error}; the original section could not be restored: {restore_error}"
                )),
            };
        }
        Ok(next)
    }

    /// Delete one section by id; `false` means it was already gone.
    pub async fn delete_section(&self, id: &str) -> Result<bool, String> {
        self.repo.delete_section(id).await
    }
}

/// The roster row a bot has before it is customized: present in the snapshot
/// with neutral defaults, never dropped and never invented as hidden.
fn default_roster_row(bot_name: &str) -> BotRosterRow {
    BotRosterRow {
        bot_name: bot_name.to_string(),
        section_id: None,
        hidden: false,
        pinned: false,
        sort_order: 0,
        is_default: false,
        title: None,
        description: None,
        updated_at: Utc::now().to_rfc3339(),
    }
}

fn next_section_sort_order(sections: &[BotSectionRow]) -> i64 {
    sections
        .iter()
        .map(|section| section.sort_order)
        .max()
        .map_or(0, |order| order.saturating_add(1))
}

/// Section ids are minted here because `POST /bot-sections` carries only a
/// name. A millisecond stamp plus a process-local sequence keeps ids unique
/// without adding a uuid dependency.
static SECTION_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn new_section_id() -> String {
    let stamp = Utc::now().timestamp_millis();
    let sequence = SECTION_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("section_{stamp}_{sequence}")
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
    use phoenix_storage_surrealdb::{BotRosterRow, BotSectionRow, BotSettingsRow, REDACTED_SECRET};
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    /// The backing rows two owner-scoped fakes can share.
    #[derive(Default)]
    struct SettingsStore {
        rows: BTreeMap<(String, String, String), BotSettingsRow>,
        routines: BTreeMap<(String, String), BotRoutine>,
        /// Operator model overrides, keyed by bot name exactly like the real
        /// repository - never by the bot's durable id.
        models: BTreeMap<String, BotModelConfig>,
    }

    /// The backing roster and section rows, keyed like the real repository:
    /// roster by `(owner, bot name)`, sections by `(owner, section name)`.
    #[derive(Default)]
    struct RosterStore {
        rows: BTreeMap<(String, String), BotRosterRow>,
        sections: BTreeMap<(String, String), BotSectionRow>,
    }

    struct FakeBotRepository {
        owner: String,
        bot: BotProfile,
        store: Arc<Mutex<SettingsStore>>,
        roster: Arc<Mutex<RosterStore>>,
        events: Vec<BotEvent>,
        requested_event_limits: Arc<Mutex<Vec<usize>>>,
        requested_inbox_ids: Arc<Mutex<Vec<String>>>,
        /// Every bot creation the fake received, so a test can see exactly
        /// what the forge asked the repository to persist.
        created: Arc<Mutex<Vec<NewBot>>>,
        fail_settings: bool,
        fail_roster: bool,
    }

    fn store() -> Arc<Mutex<SettingsStore>> {
        Arc::new(Mutex::new(SettingsStore::default()))
    }

    fn roster_store() -> Arc<Mutex<RosterStore>> {
        Arc::new(Mutex::new(RosterStore::default()))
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
            roster: roster_store(),
            events: Vec::new(),
            requested_event_limits: Arc::new(Mutex::new(Vec::new())),
            requested_inbox_ids: Arc::new(Mutex::new(Vec::new())),
            created: Arc::new(Mutex::new(Vec::new())),
            fail_settings: false,
            fail_roster: false,
        }
    }

    fn roster_repo(owner: &str, roster: Arc<Mutex<RosterStore>>) -> FakeBotRepository {
        FakeBotRepository {
            roster,
            ..repo(owner, store())
        }
    }

    fn roster_row(bot_name: &str) -> BotRosterRow {
        BotRosterRow {
            bot_name: bot_name.to_string(),
            section_id: None,
            hidden: false,
            pinned: false,
            sort_order: 0,
            is_default: false,
            title: None,
            description: None,
            updated_at: "2026-12-09T00:00:00Z".to_string(),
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
        fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotProfileRepository> {
            Arc::new(Self {
                owner: owner_id.to_string(),
                bot: BotProfile {
                    id: format!("bot_{owner_id}"),
                    ..self.bot.clone()
                },
                store: self.store.clone(),
                roster: self.roster.clone(),
                events: self.events.clone(),
                requested_event_limits: self.requested_event_limits.clone(),
                requested_inbox_ids: self.requested_inbox_ids.clone(),
                created: self.created.clone(),
                fail_settings: self.fail_settings,
                fail_roster: self.fail_roster,
            })
        }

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
            bot_id: &str,
            _unread_only: bool,
            _limit: usize,
        ) -> Result<BotInbox, String> {
            self.requested_inbox_ids
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(bot_id.to_string());
            if bot_id != self.bot.id {
                return Err(format!("bot not found: {bot_id}"));
            }
            Ok(BotInbox {
                messages: Vec::new(),
                unread_count: 0,
            })
        }

        async fn get_performance(&self, _id_or_name: &str) -> Result<BotPerformance, String> {
            Err(unused())
        }

        async fn create_bot(&self, request: NewBot) -> Result<BotProfile, String> {
            self.created
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(request.clone());
            Ok(BotProfile {
                id: format!("bot_{}", request.name),
                name: request.name,
                role: request.role,
                display_name: request.display_name.unwrap_or_default(),
                ..BotProfile::default()
            })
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

        async fn get_model_config(&self, bot_name: &str) -> Result<Option<BotModelConfig>, String> {
            Ok(self.rows().models.get(bot_name).cloned())
        }

        async fn set_model_config(&self, config: BotModelConfig) -> Result<BotModelConfig, String> {
            let mut rows = self.rows();
            rows.models.insert(config.bot_name.clone(), config.clone());
            Ok(config)
        }

        async fn clear_model_config(&self, bot_name: &str) -> Result<bool, String> {
            Ok(self.rows().models.remove(bot_name).is_some())
        }

        async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutine>, String> {
            Ok(self
                .rows()
                .routines
                .iter()
                .filter(|((owner, bot), _)| owner == &self.owner && bot == bot_name)
                .map(|(_, routine)| routine.clone())
                .collect())
        }

        async fn insert_routine(&self, row: BotRoutineRow) -> Result<BotRoutine, String> {
            let routine = BotRoutine {
                id: row.id,
                bot_id: row.bot_name.clone(),
                name: row.name.clone(),
                description: Some(row.steps.clone()).filter(|value| !value.is_empty()),
                cron_expression: Some(row.trigger.clone()).filter(|value| !value.is_empty()),
                interval_seconds: None,
                enabled: !matches!(row.state.as_str(), "disabled" | "paused"),
                last_run_at: None,
                next_run_at: None,
                total_runs: row.runs.max(0) as u64,
                steps: serde_json::from_str(&row.steps).unwrap_or_default(),
                trigger: serde_json::from_str(&row.trigger).unwrap_or(serde_json::Value::Null),
                state: row.state,
            };
            self.rows()
                .routines
                .insert((self.owner.clone(), row.bot_name), routine.clone());
            Ok(routine)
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

        async fn list_roster(&self) -> Result<Vec<BotRosterRow>, String> {
            if self.fail_roster {
                return Err("the roster store is unavailable".to_string());
            }
            let store = self.roster.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(store
                .rows
                .iter()
                .filter(|((owner, _), _)| owner == &self.owner)
                .map(|(_, row)| row.clone())
                .collect())
        }

        async fn get_roster(&self, bot_name: &str) -> Result<Option<BotRosterRow>, String> {
            if self.fail_roster {
                return Err("the roster store is unavailable".to_string());
            }
            Ok(self
                .roster
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .rows
                .get(&(self.owner.clone(), bot_name.to_string()))
                .cloned())
        }

        async fn upsert_roster(&self, row: &BotRosterRow) -> Result<(), String> {
            if self.fail_roster {
                return Err("the roster store is unavailable".to_string());
            }
            self.roster
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .rows
                .insert((self.owner.clone(), row.bot_name.clone()), row.clone());
            Ok(())
        }

        async fn set_default_roster(&self, bot_name: &str) -> Result<(), String> {
            if self.fail_roster {
                return Err("the roster store is unavailable".to_string());
            }
            let mut store = self.roster.lock().unwrap_or_else(PoisonError::into_inner);
            for ((owner, _), row) in store.rows.iter_mut() {
                if owner == &self.owner {
                    row.is_default = row.bot_name == bot_name;
                }
            }
            Ok(())
        }

        async fn list_sections(&self) -> Result<Vec<BotSectionRow>, String> {
            if self.fail_roster {
                return Err("the roster store is unavailable".to_string());
            }
            let store = self.roster.lock().unwrap_or_else(PoisonError::into_inner);
            let mut rows: Vec<BotSectionRow> = store
                .sections
                .iter()
                .filter(|((owner, _), _)| owner == &self.owner)
                .map(|(_, row)| row.clone())
                .collect();
            rows.sort_by(|left, right| {
                left.sort_order
                    .cmp(&right.sort_order)
                    .then(left.name.cmp(&right.name))
            });
            Ok(rows)
        }

        async fn upsert_section(&self, row: &BotSectionRow) -> Result<(), String> {
            if self.fail_roster {
                return Err("the roster store is unavailable".to_string());
            }
            self.roster
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sections
                .insert((self.owner.clone(), row.name.clone()), row.clone());
            Ok(())
        }

        async fn delete_section(&self, id: &str) -> Result<bool, String> {
            if self.fail_roster {
                return Err("the roster store is unavailable".to_string());
            }
            let mut store = self.roster.lock().unwrap_or_else(PoisonError::into_inner);
            let before = store.sections.len();
            store
                .sections
                .retain(|(owner, _), row| !(owner == &self.owner && row.id == id));
            Ok(store.sections.len() < before)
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
    async fn scoping_rebinds_every_call_to_one_owner() -> Result<(), Box<dyn std::error::Error>> {
        let store = store();
        let alice = BotService::new(Arc::new(repo("alice", store)));
        alice
            .put_bot_setting(
                "ops",
                "general",
                json!({ "display_name": "Alice's Ops" }),
                None,
            )
            .await?;

        // The same root service, viewed as bob: alice's row is not visible and
        // bob's write lands under bob, not under the owner the root was built
        // with.
        let bob = alice.scoped_to("bob");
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

    #[tokio::test]
    async fn roster_patch_preserves_the_other_stored_fields(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = roster_store();
        {
            let mut rows = store.lock().unwrap_or_else(PoisonError::into_inner);
            rows.rows.insert(
                ("alice".to_string(), "ops".to_string()),
                BotRosterRow {
                    section_id: Some("section_1".to_string()),
                    pinned: true,
                    sort_order: 7,
                    title: Some("Chief".to_string()),
                    description: Some("Runs the fleet".to_string()),
                    ..roster_row("ops")
                },
            );
        }
        let service = BotService::new(Arc::new(roster_repo("alice", store.clone())));

        let patched = service
            .patch_roster(
                "ops",
                RosterPatch {
                    hidden: Some(true),
                    ..RosterPatch::default()
                },
            )
            .await?;

        assert!(patched.hidden);
        assert!(patched.pinned);
        assert_eq!(patched.sort_order, 7);
        assert_eq!(patched.section_id.as_deref(), Some("section_1"));
        assert_eq!(patched.title.as_deref(), Some("Chief"));
        assert_eq!(patched.description.as_deref(), Some("Runs the fleet"));

        let stored = store.lock().unwrap_or_else(PoisonError::into_inner);
        let row = stored
            .rows
            .get(&("alice".to_string(), "ops".to_string()))
            .ok_or("the patched row was not stored")?;
        assert!(row.hidden);
        assert!(row.pinned);
        assert_eq!(row.sort_order, 7);
        Ok(())
    }

    #[tokio::test]
    async fn roster_set_default_leaves_exactly_one_default(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = roster_store();
        {
            let mut rows = store.lock().unwrap_or_else(PoisonError::into_inner);
            rows.rows
                .insert(("alice".to_string(), "ops".to_string()), roster_row("ops"));
            rows.rows.insert(
                ("alice".to_string(), "backup".to_string()),
                BotRosterRow {
                    is_default: true,
                    ..roster_row("backup")
                },
            );
        }
        let service = BotService::new(Arc::new(roster_repo("alice", store.clone())));

        let patched = service
            .patch_roster(
                "ops",
                RosterPatch {
                    is_default: Some(true),
                    ..RosterPatch::default()
                },
            )
            .await?;
        assert!(patched.is_default);

        let stored = store.lock().unwrap_or_else(PoisonError::into_inner);
        let defaults: Vec<&BotRosterRow> =
            stored.rows.values().filter(|row| row.is_default).collect();
        assert_eq!(defaults.len(), 1, "exactly one default is allowed");
        assert_eq!(defaults[0].bot_name, "ops");
        Ok(())
    }

    #[tokio::test]
    async fn roster_read_failure_is_an_error_never_an_empty_roster() {
        let mut repository = roster_repo("alice", roster_store());
        repository.fail_roster = true;
        let service = BotService::new(Arc::new(repository));

        let snapshot = service.list_roster().await;
        assert!(
            snapshot.is_err(),
            "expected the repository error, got {snapshot:?}"
        );
    }

    #[tokio::test]
    async fn roster_rows_never_cross_owners() -> Result<(), Box<dyn std::error::Error>> {
        let store = roster_store();
        let alice = BotService::new(Arc::new(roster_repo("alice", store.clone())));
        let bob = BotService::new(Arc::new(roster_repo("bob", store)));

        alice
            .patch_roster(
                "ops",
                RosterPatch {
                    hidden: Some(true),
                    sort_order: Some(3),
                    ..RosterPatch::default()
                },
            )
            .await?;

        let bob_snapshot = bob.list_roster().await?;
        let bob_agent = bob_snapshot
            .agents
            .iter()
            .find(|agent| agent.name == "ops")
            .ok_or("bob's bot is missing from his roster")?;
        assert!(!bob_agent.hidden, "bob must not see alice's hidden flag");
        assert_eq!(bob_agent.sort_order, 0);

        let alice_snapshot = alice.list_roster().await?;
        let alice_agent = alice_snapshot
            .agents
            .iter()
            .find(|agent| agent.name == "ops")
            .ok_or("alice's bot is missing from her roster")?;
        assert!(alice_agent.hidden);
        assert_eq!(alice_agent.sort_order, 3);
        Ok(())
    }

    #[tokio::test]
    async fn roster_snapshot_keeps_a_bot_without_a_row() -> Result<(), Box<dyn std::error::Error>> {
        let service = BotService::new(Arc::new(roster_repo("alice", roster_store())));

        let snapshot = service.list_roster().await?;
        assert_eq!(snapshot.agents.len(), 1);
        let agent = &snapshot.agents[0];
        assert_eq!(agent.name, "ops");
        assert_eq!(agent.section_id, None);
        assert!(!agent.hidden);
        assert!(!agent.pinned);
        assert_eq!(agent.sort_order, 0);
        assert!(!agent.is_default);
        assert_eq!(snapshot.hidden_count, 0);
        assert!(snapshot.sections.is_empty());
        assert!(!snapshot.read_at.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn roster_sections_round_trip_and_rename() -> Result<(), Box<dyn std::error::Error>> {
        let service = BotService::new(Arc::new(roster_repo("alice", roster_store())));

        assert!(service.create_section("   ").await.is_err());
        let created = service.create_section("Team A").await?;
        assert_eq!(created.name, "Team A");
        assert_eq!(created.sort_order, 0);

        let second = service.create_section("Team B").await?;
        assert_eq!(second.sort_order, 1);

        let renamed = service
            .update_section(&created.id, Some("Team C"), Some(5))
            .await?;
        assert_eq!(renamed.id, created.id);
        assert_eq!(renamed.name, "Team C");
        assert_eq!(renamed.sort_order, 5);

        let sections = service.list_sections().await?;
        assert_eq!(sections.len(), 2);
        assert!(sections.iter().any(|section| section.name == "Team C"));
        assert!(!sections.iter().any(|section| section.name == "Team A"));

        assert!(service.delete_section(&created.id).await?);
        assert!(!service.delete_section(&created.id).await?);
        assert_eq!(service.list_sections().await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn routine_create_round_trips() -> Result<(), Box<dyn std::error::Error>> {
        let service = BotService::new(Arc::new(repo("alice", store())));

        let created = service
            .create_routine(
                "ops",
                "hourly check",
                vec!["  read the queue  ".into(), String::new()],
                json!({ "schedule_type": "interval", "every_seconds": 3600 }),
            )
            .await?;
        assert_eq!(created.bot_id, "ops");
        assert_eq!(created.name, "hourly check");
        assert_eq!(created.steps, vec!["read the queue".to_string()]);
        assert_eq!(created.trigger["every_seconds"], json!(3600));
        assert!(created.enabled);

        let listed = service.list_routines("ops").await?;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, created.id);
        Ok(())
    }

    #[tokio::test]
    async fn a_duplicate_routine_name_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let service = BotService::new(Arc::new(repo("alice", store())));
        let trigger = json!({ "schedule_type": "interval", "every_seconds": 60 });

        service
            .create_routine("ops", "minute", vec!["tick".into()], trigger.clone())
            .await?;
        let duplicate = service
            .create_routine("ops", "minute", vec!["tock".into()], trigger)
            .await;
        assert!(duplicate.is_err());
        assert_eq!(service.list_routines("ops").await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn a_routine_without_steps_or_with_a_non_object_trigger_is_refused() {
        let service = BotService::new(Arc::new(repo("alice", store())));
        let trigger = json!({ "schedule_type": "interval", "every_seconds": 60 });

        assert!(service
            .create_routine("ops", "empty", Vec::new(), trigger.clone())
            .await
            .is_err());
        assert!(service
            .create_routine("ops", "blank", vec!["   ".into()], trigger.clone())
            .await
            .is_err());
        assert!(service
            .create_routine("ops", "  ", vec!["tick".into()], trigger.clone())
            .await
            .is_err());
        assert!(service
            .create_routine("ops", "bad trigger", vec!["tick".into()], json!("hourly"))
            .await
            .is_err());
        assert!(service
            .create_routine("", "no bot", vec!["tick".into()], trigger)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn an_inbox_read_accepts_a_name_and_reaches_the_durable_id() {
        let repository = Arc::new(repo("local", store()));
        let requested = repository.requested_inbox_ids.clone();
        let service = BotService::new(repository);
        let inbox = service.get_inbox("ops", true, 5).await.unwrap();
        assert_eq!(inbox.unread_count, 0);
        assert_eq!(
            *requested.lock().unwrap_or_else(PoisonError::into_inner),
            vec!["bot_local".to_string()]
        );
    }

    #[tokio::test]
    async fn an_inbox_read_for_an_unknown_bot_is_not_found() {
        let repository = Arc::new(repo("local", store()));
        let requested = repository.requested_inbox_ids.clone();
        let service = BotService::new(repository);
        let error = service.get_inbox("ghost", true, 5).await.unwrap_err();
        assert!(
            error.contains("not found"),
            "an unknown bot is named in the error: {error}"
        );
        assert!(
            requested
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty(),
            "an unknown bot must be refused before the message store is queried"
        );
    }

    #[tokio::test]
    async fn capabilities_separate_the_declared_request_from_the_measured_grant() {
        let mut repository = repo("local", store());
        repository.bot.capabilities = vec!["code_generation".into(), "research".into()];
        let declared = repository.bot.capabilities.clone();
        let service = BotService::new(Arc::new(repository));
        let scope = service.get_capabilities("ops").await.unwrap();
        assert_eq!(
            scope.requested_capabilities, declared,
            "requested is exactly what the bot declares"
        );
        assert!(
            scope.capabilities.is_empty(),
            "no grant was measured, so capabilities is empty - never a copy of the request: {:?}",
            scope.capabilities
        );
        // No ceiling was read, so nothing can be said about what was admitted.
        assert_eq!(scope.effective_capabilities, None);
        assert_eq!(scope.denied_capabilities, None);
        assert_eq!(scope.demoted_capabilities, None);
        assert_eq!(scope.effect, "not_measured");
        let names: Vec<&str> = scope
            .known_capabilities
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert!(names.contains(&"code_generation"));
    }

    #[tokio::test]
    async fn model_config_tools_reach_the_name_keyed_store_from_an_id(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let store = store();
        let service = BotService::new(Arc::new(repo("local", store.clone())));

        // The durable id is `bot_local`; the model store is keyed by `ops`.
        let saved = service
            .set_model_config(BotModelConfig {
                bot_name: "bot_local".to_string(),
                model: "m1".to_string(),
                ..BotModelConfig::default()
            })
            .await?;
        assert_eq!(
            saved.bot_name, "ops",
            "the saved row names the canonical bot"
        );
        {
            let rows = store.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(
                rows.models.keys().cloned().collect::<Vec<_>>(),
                vec!["ops".to_string()],
                "an id must be normalized before it can become a store key"
            );
        }

        let read = service.get_model_config("bot_local").await?;
        assert_eq!(read.map(|config| config.model), Some("m1".to_string()));
        assert!(service.clear_model_config("bot_local").await?);
        assert!(service.get_model_config("ops").await?.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn model_config_tools_refuse_an_unknown_bot() {
        let service = BotService::new(Arc::new(repo("local", store())));

        let read = service.get_model_config("ghost").await;
        assert!(
            read.as_ref()
                .is_err_and(|error| error.contains("not found")),
            "an unknown bot is named, not silently treated as unconfigured: {read:?}"
        );
        assert!(service
            .set_model_config(BotModelConfig {
                bot_name: "ghost".to_string(),
                model: "m".to_string(),
                ..BotModelConfig::default()
            })
            .await
            .is_err());
        assert!(service.clear_model_config("ghost").await.is_err());
    }

    /// The create route forwards the catalog slug as `template`; the forge
    /// must resolve it to the starter role instead of silently ignoring it.
    #[tokio::test]
    async fn a_forge_template_selects_the_role_instead_of_being_ignored(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let repository = repo("alice", store());
        let created = repository.created.clone();
        let service = BotService::new(Arc::new(repository));

        let result = service
            .forge(
                ForgeRequest {
                    name: "starter".to_string(),
                    display_name: None,
                    role: None,
                    soul: None,
                    template: Some("researcher".to_string()),
                    department: None,
                    model: None,
                    capabilities: Vec::new(),
                    toolsets: Vec::new(),
                    skills: Vec::new(),
                    budget: None,
                    max_concurrency: None,
                    metadata: None,
                },
                "operator",
            )
            .await?;
        assert!(result.ok, "the forge should succeed: {}", result.reason);

        let created = created.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(created.len(), 1, "one bot was created");
        assert_eq!(
            created[0].role, "researcher",
            "the template must choose the starter role"
        );
        assert_eq!(
            created[0].display_name.as_deref(),
            Some("Deep Researcher"),
            "the preset names the starter"
        );
        Ok(())
    }
}
