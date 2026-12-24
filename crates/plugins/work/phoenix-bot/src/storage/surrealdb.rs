use async_trait::async_trait;
use chrono::Utc;
use std::sync::Arc;

use super::projection::stored_string_list;
use super::repository::{BotProfileRepository, SETTINGS_CONFLICT_PREFIX};
use crate::domain::HEARTBEAT_STALE_SECONDS;
use crate::domain::*;
use crate::presets::get_role_preset;

pub struct SurrealBotStore {
    core_repo: Arc<dyn phoenix_storage_surrealdb::BotRepository>,
    config_repo: Option<Arc<dyn phoenix_storage_surrealdb::BotConfigRepository>>,
    messages: Option<Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>>,
    roster: Option<Arc<dyn phoenix_storage_surrealdb::BotRosterRepository>>,
}

impl SurrealBotStore {
    pub fn new(core_repo: Arc<dyn phoenix_storage_surrealdb::BotRepository>) -> Self {
        Self {
            core_repo,
            config_repo: None,
            messages: None,
            roster: None,
        }
    }

    pub fn with_config(
        mut self,
        config: Arc<dyn phoenix_storage_surrealdb::BotConfigRepository>,
    ) -> Self {
        self.config_repo = Some(config);
        self
    }

    pub fn with_messages(
        mut self,
        messages: Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>,
    ) -> Self {
        self.messages = Some(messages);
        self
    }

    /// Mount the owner-scoped roster repository. Without it the roster API
    /// answers with an error instead of pretending the roster is empty.
    pub fn with_roster(
        mut self,
        roster: Arc<dyn phoenix_storage_surrealdb::BotRosterRepository>,
    ) -> Self {
        self.roster = Some(roster);
        self
    }

    /// Project a stored bot row onto the plugin's profile contract.
    ///
    /// The declared lists are exactly what the row stores: the role preset is
    /// advice for the UI (`bot_json`'s `suggested_*` keys), never a value to
    /// mix into a declaration. An editor baselined on a preset would save it
    /// back into the profile (H4-3).
    pub fn to_domain_bot(row: phoenix_storage_surrealdb::BotRow) -> BotProfile {
        let capabilities = stored_string_list("capabilities", &row.capabilities);
        let toolsets = stored_string_list("toolsets", &row.toolsets);
        let skills = stored_string_list("skills", &row.skills);

        let state = BotState::parse(row.state.as_str()).unwrap_or(BotState::Active);
        let paused = row.paused_at.as_deref().is_some();

        let created_at = chrono::DateTime::parse_from_rfc3339(&row.created_at)
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let updated_at = row
            .updated_at
            .as_deref()
            .and_then(|u| chrono::DateTime::parse_from_rfc3339(u).ok())
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or(created_at);

        BotProfile {
            id: row.id,
            name: row.name.clone(),
            display_name: row.display_name.unwrap_or_else(|| row.name.clone()),
            role: row.role,
            state,
            status: row.state.clone(),
            alive: !matches!(state, BotState::Archived | BotState::Suspended),
            model: row.model,
            soul: row.soul,
            department: row.department,
            capabilities,
            toolsets,
            skills,
            budget: row
                .budget
                .as_deref()
                .and_then(|b| serde_json::from_str(b).ok()),
            max_concurrency: row.max_concurrency as u32,
            paused,
            paused_reason: row.paused_reason.clone(),
            paused_at: row
                .paused_at
                .as_deref()
                .and_then(|p| chrono::DateTime::parse_from_rfc3339(p).ok())
                .map(|dt| dt.with_timezone(&Utc)),
            dispatchable: state.is_dispatchable() && row.paused_reason.is_none(),
            last_heartbeat_at: row
                .last_heartbeat_at
                .as_deref()
                .and_then(|p| chrono::DateTime::parse_from_rfc3339(p).ok())
                .map(|dt| dt.with_timezone(&Utc)),
            heartbeat_task_id: row.heartbeat_task_id,
            heartbeat_details: row.heartbeat_details,
            version: row.version,
            metadata: row
                .metadata
                .as_deref()
                .and_then(|m| serde_json::from_str(m).ok()),
            created_at,
            updated_at,
            last_active: updated_at,
            archived_at: row
                .archived_at
                .as_deref()
                .and_then(|p| chrono::DateTime::parse_from_rfc3339(p).ok())
                .map(|dt| dt.with_timezone(&Utc)),
        }
    }

    fn to_event(row: phoenix_storage_surrealdb::WorkforceEventRow) -> BotEvent {
        BotEvent {
            id: row.id,
            kind: row.kind,
            from_state: row.from_state,
            to_state: row.to_state,
            actor: row.actor,
            message: row.message,
            payload: serde_json::from_str(&row.payload).unwrap_or(serde_json::Value::Null),
            created_at: chrono::DateTime::parse_from_rfc3339(&row.created_at)
                .map(|value| value.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
        }
    }

    /// Decode one stored routine row. The steps and trigger are JSON text the
    /// routine consumer owns, so an unreadable value is a storage error rather
    /// than a silently empty routine.
    fn routine_from_row(
        row: phoenix_storage_surrealdb::BotRoutineRow,
    ) -> Result<BotRoutine, String> {
        let phoenix_storage_surrealdb::BotRoutineRow {
            id,
            bot_name,
            name,
            steps: raw_steps,
            trigger: raw_trigger,
            state,
            runs,
            ..
        } = row;
        let steps: Vec<String> = if raw_steps.trim().is_empty() {
            Vec::new()
        } else {
            serde_json::from_str(&raw_steps)
                .map_err(|error| format!("routine '{name}' has unreadable steps: {error}"))?
        };
        let trigger: serde_json::Value = if raw_trigger.trim().is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(&raw_trigger)
                .map_err(|error| format!("routine '{name}' has an unreadable trigger: {error}"))?
        };
        Ok(BotRoutine {
            id,
            bot_id: bot_name,
            name,
            description: Some(raw_steps.clone()).filter(|value| !value.is_empty()),
            cron_expression: Some(raw_trigger.clone()).filter(|value| !value.is_empty()),
            interval_seconds: None,
            enabled: !matches!(state.as_str(), "disabled" | "paused"),
            last_run_at: None,
            next_run_at: None,
            total_runs: runs.max(0) as u64,
            steps,
            trigger,
            state,
        })
    }
}

#[async_trait]
impl BotProfileRepository for SurrealBotStore {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotProfileRepository> {
        Arc::new(SurrealBotStore {
            core_repo: self.core_repo.scoped_to(owner_id),
            config_repo: self
                .config_repo
                .as_ref()
                .map(|repository| repository.scoped_to(owner_id)),
            messages: self
                .messages
                .as_ref()
                .map(|repository| repository.scoped_to(owner_id)),
            roster: self
                .roster
                .as_ref()
                .map(|repository| repository.scoped_to(owner_id)),
        })
    }

    async fn get_bot(&self, id_or_name: &str) -> Result<Option<BotProfile>, String> {
        let row = self
            .core_repo
            .get_bot(id_or_name)
            .await
            .map_err(|e| e.to_string())?;
        Ok(row.map(Self::to_domain_bot))
    }

    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotProfile>, String> {
        let rows = self
            .core_repo
            .list_bots(state, department, limit)
            .await
            .map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(Self::to_domain_bot).collect())
    }

    async fn get_health_overview(&self) -> Result<FleetHealthOverview, String> {
        // Read the raw rows: the domain profile drops an unreadable heartbeat
        // timestamp, and this overview must distinguish "unreadable" from
        // "never recorded" instead of reporting both as healthy.
        let rows = self
            .core_repo
            .list_bots(None, None, FLEET_HEALTH_BOT_LIMIT)
            .await
            .map_err(|error| error.to_string())?;
        // The list is bounded, so a full page is only known to be the whole
        // fleet when the store's own count says so. A backend that cannot
        // count leaves the total unknown and the answer discloses the cap.
        let total = match self.core_repo.count_bots().await {
            Ok(total) => Some(total),
            Err(error) => {
                tracing::warn!(
                    %error,
                    "the bot store cannot count the fleet; the health overview reports its read cap instead"
                );
                None
            }
        };
        // A failed kill-switch read is an error, not "the switch is off".
        let kill_switch = self
            .core_repo
            .get_kill_switch()
            .await
            .map_err(|error| error.to_string())?
            .active;
        Ok(health_overview_from_rows(
            rows,
            total,
            FLEET_HEALTH_BOT_LIMIT,
            kill_switch,
            Utc::now(),
        ))
    }

    async fn get_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<BotInbox, String> {
        let rows = match &self.messages {
            Some(messages) => messages
                .bot_inbox(bot_id, unread_only, limit.clamp(1, 200))
                .await
                .map_err(|error| error.to_string())?,
            None => Vec::new(),
        };
        let unread = self
            .core_repo
            .bot_inbox_unread_count(bot_id)
            .await
            .map_err(|error| error.to_string())?;
        let messages = rows
            .into_iter()
            .map(|row| InboxMessage {
                id: row.id,
                from_bot: row.from_bot,
                to_bot: row.to_bot,
                swarm_id: row.swarm_id,
                content: row.content,
                status: row.status,
                created_at: chrono::DateTime::parse_from_rfc3339(&row.created_at)
                    .map(|value| value.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
            .collect();
        Ok(BotInbox {
            messages,
            unread_count: unread,
        })
    }

    async fn get_performance(&self, id_or_name: &str) -> Result<BotPerformance, String> {
        let bot = self
            .get_bot(id_or_name)
            .await?
            .ok_or_else(|| "bot not found".to_string())?;
        let usage = self
            .core_repo
            .bot_usage_totals(&bot.id)
            .await
            .map_err(|error| error.to_string())?;
        let routines = match &self.config_repo {
            Some(repository) => {
                let rows = repository
                    .list_routines(&bot.name)
                    .await
                    .map_err(|error| error.to_string())?;
                Some((
                    rows.len() as u64,
                    rows.iter().map(|row| row.runs.max(0) as u64).sum::<u64>(),
                ))
            }
            None => None,
        };
        Ok(performance_from_usage(&bot, usage, routines))
    }

    async fn create_bot(&self, request: NewBot) -> Result<BotProfile, String> {
        request.validate()?;
        let preset = get_role_preset(&request.role);
        let soul = request
            .soul
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| Some(preset.default_soul.to_string()));
        let row = self
            .core_repo
            .create_bot(phoenix_storage_surrealdb::BotSpec {
                name: &request.name,
                display_name: request.display_name.as_deref(),
                role: &request.role,
                soul: soul.as_deref(),
                model: request.model.as_deref(),
                department: request.department.as_deref(),
                capabilities: &request.capabilities,
                toolsets: &request.toolsets,
                skills: &request.skills,
                budget: request.budget,
                max_concurrency: request.max_concurrency,
                metadata: request.metadata.as_ref(),
                actor: &request.actor,
            })
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
    }

    async fn patch_bot(
        &self,
        id: &str,
        patch: BotPatch,
        actor: &str,
    ) -> Result<BotProfile, String> {
        if let Some(budget) = patch.budget.as_ref() {
            if budget.is_unlimited() {
                return Err("a bot budget must set at least one limit".into());
            }
        }
        let row = self
            .core_repo
            .patch_bot(id, patch, actor)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
    }

    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotProfile, String> {
        let row = self
            .core_repo
            .pause_bot(id, reason, actor)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
    }

    async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotProfile, String> {
        let row = self
            .core_repo
            .resume_bot(id, actor)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
    }

    async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotProfile, String> {
        let row = self
            .core_repo
            .wake_bot(id, actor)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
    }

    async fn archive_bot(&self, id: &str, reason: &str, actor: &str) -> Result<BotProfile, String> {
        let row = self
            .core_repo
            .archive_bot(id, reason, actor)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
    }

    async fn delete_bot(&self, id: &str, actor: &str) -> Result<bool, String> {
        self.core_repo
            .delete_bot(id, actor)
            .await
            .map_err(|e| e.to_string())
    }

    async fn transition_bot(
        &self,
        id: &str,
        target: BotState,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<BotProfile, String> {
        let current = self
            .get_bot(id)
            .await?
            .ok_or_else(|| format!("bot not found: {id}"))?;
        // The explicit table decides which repository verbs reach the target;
        // a refused pair is an error, never a success that keeps the old state.
        let verbs = transition_plan(current.state, current.paused, target)?;
        let mut updated: Option<phoenix_storage_surrealdb::BotRow> = None;
        for verb in verbs {
            let row = match verb {
                BotVerb::Resume => self.core_repo.resume_bot(&current.id, actor).await,
                BotVerb::Wake => self.core_repo.wake_bot(&current.id, actor).await,
                BotVerb::Pause => {
                    self.core_repo
                        .pause_bot(
                            &current.id,
                            reason.unwrap_or("suspended by the operator"),
                            actor,
                        )
                        .await
                }
                BotVerb::Archive => {
                    self.core_repo
                        .archive_bot(
                            &current.id,
                            reason.unwrap_or("archived by the operator"),
                            actor,
                        )
                        .await
                }
            }
            .map_err(|error| error.to_string())?;
            updated = Some(row);
        }
        let bot = match updated {
            Some(row) => Self::to_domain_bot(row),
            None => current,
        };
        if !transition_reached(target, &bot) {
            return Err(format!(
                "the bot store did not reach `{}`: it reports `{}`{}",
                target.as_str(),
                bot.state.as_str(),
                if bot.paused { " while paused" } else { "" }
            ));
        }
        Ok(bot)
    }

    async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> Result<BotProfile, String> {
        let row = self
            .core_repo
            .heartbeat_bot(id, task_id, details)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
    }

    async fn list_events(&self, bot_id: &str, limit: usize) -> Result<Vec<BotEvent>, String> {
        let rows = self
            .core_repo
            .bot_events(bot_id, limit.clamp(1, 500))
            .await
            .map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(Self::to_event).collect())
    }

    async fn list_soul_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<ProfileRevision>, String> {
        let rows = self
            .core_repo
            .list_bot_profile_revisions(bot_id, limit.clamp(1, 500))
            .await
            .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|row| ProfileRevision {
                id: format!("{}#{}", row.bot_id, row.revision),
                revision: row.revision,
                soul: row.soul,
                source: row.source,
                author: row.author,
                note: row.note,
                created_at: chrono::DateTime::parse_from_rfc3339(&row.created_at)
                    .map(|value| value.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now()),
            })
            .collect())
    }

    async fn get_kill_switch(&self) -> Result<KillSwitchState, String> {
        let row = self
            .core_repo
            .get_kill_switch()
            .await
            .map_err(|e| e.to_string())?;
        Ok(kill_switch_state(row))
    }

    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchState, String> {
        let row = self
            .core_repo
            .set_kill_switch(active, reason, actor)
            .await
            .map_err(|e| e.to_string())?;
        Ok(kill_switch_state(row))
    }

    async fn get_model_config(&self, bot_name: &str) -> Result<Option<BotModelConfig>, String> {
        let Some(config) = &self.config_repo else {
            return Ok(None);
        };
        let row = config
            .get_model_config(bot_name)
            .await
            .map_err(|e| e.to_string())?;
        Ok(row.map(|row| BotModelConfig {
            bot_name: row.bot_name,
            model: row.model,
            provider: row.provider,
            params: serde_json::from_str(&row.params).unwrap_or(serde_json::Value::Null),
        }))
    }

    async fn set_model_config(&self, config: BotModelConfig) -> Result<BotModelConfig, String> {
        let Some(repo) = &self.config_repo else {
            return Err("the model configuration repository is not mounted".into());
        };
        let params = serde_json::to_string(&config.params).map_err(|e| e.to_string())?;
        let row = phoenix_storage_surrealdb::BotModelConfigRow {
            bot_name: config.bot_name.clone(),
            model: config.model.clone(),
            provider: config.provider.clone(),
            params,
            updated_at: Utc::now().to_rfc3339(),
        };
        repo.set_model_config(&row)
            .await
            .map_err(|e| e.to_string())?;
        Ok(config)
    }

    async fn clear_model_config(&self, bot_name: &str) -> Result<bool, String> {
        let Some(repo) = &self.config_repo else {
            return Err("the model configuration repository is not mounted".into());
        };
        repo.delete_model_config(bot_name)
            .await
            .map_err(|e| e.to_string())
    }

    async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutine>, String> {
        let Some(repo) = &self.config_repo else {
            return Ok(Vec::new());
        };
        let rows = repo
            .list_routines(bot_name)
            .await
            .map_err(|e| e.to_string())?;
        rows.into_iter().map(Self::routine_from_row).collect()
    }

    async fn insert_routine(
        &self,
        row: phoenix_storage_surrealdb::BotRoutineRow,
    ) -> Result<BotRoutine, String> {
        let Some(repo) = &self.config_repo else {
            return Err("the routine repository is not mounted".into());
        };
        repo.insert_routine(&row).await.map_err(|e| e.to_string())?;
        Self::routine_from_row(row)
    }

    async fn list_bot_settings(
        &self,
        bot_name: &str,
    ) -> Result<Vec<phoenix_storage_surrealdb::BotSettingsRow>, String> {
        let Some(repo) = &self.config_repo else {
            return Err(SETTINGS_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.list_bot_settings(bot_name)
            .await
            .map_err(settings_store_error)
    }

    async fn get_bot_setting(
        &self,
        bot_name: &str,
        section: &str,
    ) -> Result<Option<phoenix_storage_surrealdb::BotSettingsRow>, String> {
        let Some(repo) = &self.config_repo else {
            return Err(SETTINGS_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.get_bot_setting(bot_name, section)
            .await
            .map_err(settings_store_error)
    }

    async fn put_bot_setting(
        &self,
        bot_name: &str,
        bot_id: &str,
        section: &str,
        value: &serde_json::Value,
        expected_version: Option<i64>,
    ) -> Result<phoenix_storage_surrealdb::BotSettingsRow, String> {
        let Some(repo) = &self.config_repo else {
            return Err(SETTINGS_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.put_bot_setting(bot_name, bot_id, section, value, expected_version)
            .await
            .map_err(settings_store_error)
    }

    async fn list_roster(&self) -> Result<Vec<phoenix_storage_surrealdb::BotRosterRow>, String> {
        let Some(repo) = &self.roster else {
            return Err(ROSTER_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.list_roster().await.map_err(|error| error.to_string())
    }

    async fn get_roster(
        &self,
        bot_name: &str,
    ) -> Result<Option<phoenix_storage_surrealdb::BotRosterRow>, String> {
        let Some(repo) = &self.roster else {
            return Err(ROSTER_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.get_roster(bot_name)
            .await
            .map_err(|error| error.to_string())
    }

    async fn upsert_roster(
        &self,
        row: &phoenix_storage_surrealdb::BotRosterRow,
    ) -> Result<(), String> {
        let Some(repo) = &self.roster else {
            return Err(ROSTER_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.upsert_roster(row)
            .await
            .map_err(|error| error.to_string())
    }

    async fn set_default_roster(&self, bot_name: &str) -> Result<(), String> {
        let Some(repo) = &self.roster else {
            return Err(ROSTER_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.set_default(bot_name)
            .await
            .map_err(|error| error.to_string())
    }

    async fn list_sections(&self) -> Result<Vec<phoenix_storage_surrealdb::BotSectionRow>, String> {
        let Some(repo) = &self.roster else {
            return Err(ROSTER_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.list_sections()
            .await
            .map_err(|error| error.to_string())
    }

    async fn upsert_section(
        &self,
        row: &phoenix_storage_surrealdb::BotSectionRow,
    ) -> Result<(), String> {
        let Some(repo) = &self.roster else {
            return Err(ROSTER_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.upsert_section(row)
            .await
            .map_err(|error| error.to_string())
    }

    async fn delete_section(&self, id: &str) -> Result<bool, String> {
        let Some(repo) = &self.roster else {
            return Err(ROSTER_REPOSITORY_UNMOUNTED.to_string());
        };
        repo.delete_section(id)
            .await
            .map_err(|error| error.to_string())
    }
}

/// The roster API is only honest when its repository is really mounted: a
/// missing one is an error, never an empty roster.
const ROSTER_REPOSITORY_UNMOUNTED: &str = "the bot roster repository is not mounted";

/// The settings API is only honest when the repository is really mounted: a
/// missing one is an error, never an empty settings index.
const SETTINGS_REPOSITORY_UNMOUNTED: &str = "the bot settings repository is not mounted";

/// Keep a repository conflict recognizable across the `String`-error trait
/// boundary; the service maps the prefix back to its typed conflict.
fn settings_store_error(error: phoenix_core::PhoenixError) -> String {
    match error {
        phoenix_core::PhoenixError::Conflict(detail) => {
            format!("{SETTINGS_CONFLICT_PREFIX}{detail}")
        }
        other => other.to_string(),
    }
}

/// A heartbeat as the store recorded it: parsed, aged, or provably unreadable.
#[derive(Debug, Clone, Copy, Default)]
struct HeartbeatReading {
    at: Option<chrono::DateTime<Utc>>,
    age_seconds: Option<i64>,
    parse_error: bool,
}

/// A heartbeat older than this no longer counts as an answer at all.
///
/// [`HEARTBEAT_STALE_SECONDS`] is the lease window; this longer window is the
/// point at which the client stops calling a worker reachable ("Dead · no
/// heartbeat for over five minutes"). Both are facts about the timestamp, not
/// guesses about the process.
const HEARTBEAT_DEAD_SECONDS: i64 = 300;

/// Parse one raw heartbeat timestamp without hiding an unreadable value.
fn read_heartbeat(raw: Option<&str>, now: chrono::DateTime<Utc>) -> HeartbeatReading {
    let Some(raw) = raw else {
        return HeartbeatReading::default();
    };
    match chrono::DateTime::parse_from_rfc3339(raw) {
        Ok(parsed) => {
            let at = parsed.with_timezone(&Utc);
            HeartbeatReading {
                at: Some(at),
                age_seconds: Some((now - at).num_seconds()),
                parse_error: false,
            }
        }
        // The timestamp exists but cannot be read: say so instead of
        // rendering it as "no heartbeat".
        Err(_) => HeartbeatReading {
            at: None,
            age_seconds: None,
            parse_error: true,
        },
    }
}

/// The most bots one health-overview read can hold.
///
/// `BotRepository::list_bots` returns at most 500 rows per call, so a larger
/// request would be silently clamped anyway; the overview names this cap in
/// its answer instead of presenting a prefix as the whole fleet.
const FLEET_HEALTH_BOT_LIMIT: usize = 500;

/// Whether a bounded fleet read is known to be incomplete.
///
/// A read shorter than the cap is complete by construction (a `LIMIT` query
/// returns everything when it returns fewer rows). A full page is complete
/// only when the store's count proves it; without a count, completeness cannot
/// be proven and the answer discloses the cap.
fn fleet_read_is_truncated(read: usize, total: Option<usize>, limit: usize) -> bool {
    if read < limit {
        return false;
    }
    total.map_or(true, |total| total > read)
}

/// Build the overview from the rows one bounded read returned, the store's
/// fleet count when it could answer, and the kill-switch position.
fn health_overview_from_rows(
    rows: Vec<phoenix_storage_surrealdb::BotRow>,
    total: Option<usize>,
    limit: usize,
    kill_switch: bool,
    now: chrono::DateTime<Utc>,
) -> FleetHealthOverview {
    let health_rows: Vec<BotHealthRow> = rows
        .into_iter()
        .map(|row| {
            let heartbeat = read_heartbeat(row.last_heartbeat_at.as_deref(), now);
            classify_health(&SurrealBotStore::to_domain_bot(row), heartbeat)
        })
        .collect();
    let summary = health_summary(&health_rows);
    let fleet_health_score = fleet_health_score(&summary);
    let stalled_workers = health_rows
        .iter()
        .filter(|row| row.liveness == "stalled")
        .map(|row| row.bot_name.clone())
        .collect();
    let truncated = fleet_read_is_truncated(health_rows.len(), total, limit);
    FleetHealthOverview {
        timestamp: now,
        summary,
        fleet_health_score,
        bots: health_rows,
        stalled_workers,
        kill_switch,
        truncated,
        bot_limit: limit,
    }
}

/// One bot's liveness row.
///
/// The word is chosen from what the record proves: a bot with no heartbeat is
/// `idle` and not responsive - nothing has ever answered for it - while only a
/// fresh heartbeat earns `healthy`. The summary is counted from these rows, so
/// the two can never disagree.
fn classify_health(bot: &BotProfile, heartbeat: HeartbeatReading) -> BotHealthRow {
    let age = heartbeat.age_seconds;
    let overdue = age.is_some_and(|seconds| seconds > HEARTBEAT_STALE_SECONDS);
    let silent = age.is_some_and(|seconds| seconds > HEARTBEAT_DEAD_SECONDS);
    let holds_task = bot.heartbeat_task_id.is_some();
    let liveness = match bot.state {
        BotState::Archived => "archived",
        BotState::Suspended => "suspended",
        BotState::Sleeping => "sleeping",
        _ if bot.paused => "paused",
        _ if heartbeat.parse_error => "unknown",
        _ if age.is_none() => "idle",
        _ if !overdue => "healthy",
        _ if silent && holds_task => "stalled",
        _ if silent => "dead",
        _ => "stale",
    };
    BotHealthRow {
        bot_name: bot.name.clone(),
        status: bot.status.clone(),
        liveness: liveness.into(),
        // A missing or unreadable heartbeat is not an answer: it is
        // specifically not responsive rather than assumed reachable.
        is_responsive: bot.alive
            && !bot.paused
            && !heartbeat.parse_error
            && age.is_some_and(|seconds| seconds <= HEARTBEAT_DEAD_SECONDS),
        seconds_since_heartbeat: age,
        last_heartbeat: heartbeat.at,
        active_task_id: bot.heartbeat_task_id.clone(),
        lease_expired: overdue,
        heartbeat_parse_error: heartbeat.parse_error,
    }
}

/// Count the fleet summary from the classified rows, so every counter is the
/// number of rows that actually carry that word.
///
/// Rows classified `idle` or `unknown` have no counter of their own; they stay
/// in `total` and are visible in the rows, never counted as healthy.
fn health_summary(rows: &[BotHealthRow]) -> HealthSummary {
    let count = |word: &str| rows.iter().filter(|row| row.liveness == word).count();
    HealthSummary {
        total: rows.len(),
        healthy: count("healthy"),
        stale: count("stale"),
        stalled: count("stalled"),
        dead: count("dead"),
        sleeping: count("sleeping"),
        suspended: count("suspended"),
        archived: count("archived"),
        paused: count("paused"),
    }
}

/// The share of the fleet that a fresh heartbeat proves healthy.
///
/// An empty fleet scores zero, not one: a perfect score must be earned by a
/// measured bot, never granted to a fleet that does not exist.
fn fleet_health_score(summary: &HealthSummary) -> f64 {
    if summary.total == 0 {
        return 0.0;
    }
    summary.healthy as f64 / summary.total as f64
}

/// Project the measured usage totals onto the performance contract.
///
/// The usage totals carry runs, tokens and cost - that is all this build
/// records per bot. Completion, failure, duration and reputation are `None`
/// rather than invented, and `basis` says so in words the client renders.
fn performance_from_usage(
    bot: &BotProfile,
    usage: phoenix_storage_surrealdb::BotUsageTotals,
    routines: Option<(u64, u64)>,
) -> BotPerformance {
    BotPerformance {
        bot_id: bot.id.clone(),
        bot_name: bot.name.clone(),
        display_name: bot.display_name.clone(),
        role: bot.role.clone(),
        department: bot.department.clone(),
        // No reputation model is measured here, so there is no score and no
        // tier; a token count is not a reputation.
        reputation_score: None,
        reputation_tier: "unrated".to_string(),
        success_rate_percent: None,
        total_runs: usage.runs.max(0) as f64,
        completed_runs: None,
        failed_runs: None,
        avg_duration_seconds: None,
        routine_runs: routines.map(|(_, runs)| runs),
        routines: routines.map(|(count, _)| count),
        basis: "usage totals only: runs, tokens and cost are measured; per-run completion, failure, duration and reputation are not recorded per bot in this build".to_string(),
        usage: BotUsage {
            runs: usage.runs.max(0) as u64,
            input_tokens: usage.input_tokens.max(0) as u64,
            output_tokens: usage.output_tokens.max(0) as u64,
            cost_micros: usage.cost_micros.max(0) as u64,
        },
    }
}

/// Project a stored kill-switch row onto the plugin contract.
///
/// `engaged_at` dates an engagement, so it is only reported while the switch
/// is engaged. The row's `changed_at` is also set on a disengage (the host
/// calls it exactly that), and echoing it as "engaged at" would date an
/// engagement that is not active.
///
/// An engaged switch whose `changed_at` is missing or unreadable keeps
/// `engaged_at` as the typed `None` (a date is never invented) but says why in
/// `engaged_at_error` and logs a warning: silence would read as "engaged at an
/// unknown time" without any hint that the stored date was dropped.
fn kill_switch_state(row: phoenix_storage_surrealdb::KillSwitchRow) -> KillSwitchState {
    let mut engaged_at = None;
    let mut engaged_at_error = None;
    if row.active {
        match row.changed_at.as_deref() {
            Some(raw) => match chrono::DateTime::parse_from_rfc3339(raw) {
                Ok(value) => engaged_at = Some(value.with_timezone(&Utc)),
                Err(error) => {
                    let reason = format!(
                        "the stored changed_at `{raw}` is not an RFC 3339 timestamp: {error}"
                    );
                    tracing::warn!(
                        changed_at = raw,
                        %error,
                        "the engaged kill switch has an unreadable changed_at; engaged_at is unknown"
                    );
                    engaged_at_error = Some(reason);
                }
            },
            None => {
                let reason =
                    "the switch is engaged but the store recorded no changed_at".to_string();
                tracing::warn!("the engaged kill switch has no changed_at; engaged_at is unknown");
                engaged_at_error = Some(reason);
            }
        }
    }
    KillSwitchState {
        engaged: row.active,
        reason: row.reason,
        engaged_at,
        engaged_at_error,
    }
}

#[cfg(test)]
mod honesty_tests {
    use super::*;

    fn bot(name: &str) -> BotProfile {
        BotProfile {
            id: format!("bot_{name}"),
            name: name.to_string(),
            ..BotProfile::default()
        }
    }

    #[test]
    fn a_bot_with_runs_is_not_given_a_perfect_success_rate() {
        let performance = performance_from_usage(
            &bot("quill"),
            phoenix_storage_surrealdb::BotUsageTotals {
                runs: 5,
                input_tokens: 40,
                output_tokens: 60,
                cost_micros: 7,
            },
            None,
        );
        assert_eq!(performance.total_runs, 5.0);
        assert_eq!(performance.success_rate_percent, None);
        assert_eq!(performance.completed_runs, None);
        assert_eq!(performance.failed_runs, None);
        assert_eq!(performance.avg_duration_seconds, None);
        assert_eq!(
            performance.routines, None,
            "an unmounted routine store is not zero routines"
        );
        assert_eq!(performance.usage.input_tokens, 40);
        assert_eq!(performance.usage.cost_micros, 7);
    }

    #[test]
    fn reputation_is_not_derived_from_token_volume() {
        let performance = performance_from_usage(
            &bot("quill"),
            phoenix_storage_surrealdb::BotUsageTotals {
                runs: 3,
                input_tokens: 1_000,
                output_tokens: 1_000,
                cost_micros: 0,
            },
            Some((2, 9)),
        );
        assert_eq!(performance.reputation_score, None);
        assert_eq!(performance.reputation_tier, "unrated");
        assert_eq!(performance.routines, Some(2));
        assert_eq!(performance.routine_runs, Some(9));
    }

    #[test]
    fn a_disengaged_kill_switch_reports_no_engagement_time() {
        let released = kill_switch_state(phoenix_storage_surrealdb::KillSwitchRow {
            active: false,
            reason: Some("released".into()),
            changed_at: Some("2026-12-17T00:00:00Z".into()),
        });
        assert!(!released.engaged);
        assert_eq!(released.engaged_at, None);

        let engaged = kill_switch_state(phoenix_storage_surrealdb::KillSwitchRow {
            active: true,
            reason: None,
            changed_at: Some("2026-12-17T00:00:00Z".into()),
        });
        assert!(engaged.engaged);
        assert!(engaged.engaged_at.is_some());
    }

    #[test]
    fn an_engaged_kill_switch_with_an_unreadable_changed_at_says_why_it_has_no_date() {
        let state = kill_switch_state(phoenix_storage_surrealdb::KillSwitchRow {
            active: true,
            reason: Some("incident".into()),
            changed_at: Some("yesterday-ish".into()),
        });
        assert!(
            state.engaged,
            "an unreadable date does not disengage the switch"
        );
        assert_eq!(
            state.engaged_at, None,
            "an unreadable changed_at is unknown, never invented"
        );
        let wire = serde_json::to_value(&state).expect("the state serializes");
        let reason = wire
            .get("engaged_at_error")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        assert!(
            reason.contains("yesterday-ish"),
            "the state must surface why engaged_at is unknown instead of dropping it silently: {wire}"
        );
    }

    #[test]
    fn the_capability_catalog_names_real_capabilities() {
        let catalog = known_capabilities();
        let names: Vec<&str> = catalog.iter().map(|entry| entry.name.as_str()).collect();
        // A coder and a researcher preset capability - the catalog is the
        // vocabulary the profiles actually use, not a private list.
        assert!(names.contains(&"code_generation"));
        assert!(names.contains(&"research"));
        // No rank is recorded, so every entry is unknown rather than rank 0.
        assert!(catalog.iter().all(|entry| entry.rank.is_none()));
    }
}

#[cfg(test)]
mod health_tests {
    use super::*;

    fn bot(name: &str, heartbeat_minutes_ago: Option<i64>) -> BotProfile {
        let now = Utc::now();
        BotProfile {
            name: name.to_string(),
            state: BotState::Active,
            status: "active".to_string(),
            alive: true,
            last_heartbeat_at: heartbeat_minutes_ago
                .map(|minutes| now - chrono::Duration::minutes(minutes)),
            ..BotProfile::default()
        }
    }

    fn row_for(bot: &BotProfile) -> BotHealthRow {
        let now = Utc::now();
        let raw = bot.last_heartbeat_at.map(|at| at.to_rfc3339());
        classify_health(bot, read_heartbeat(raw.as_deref(), now))
    }

    #[test]
    fn a_missing_heartbeat_is_idle_and_not_responsive() {
        let row = row_for(&bot("quill", None));
        assert_eq!(row.liveness, "idle");
        assert!(
            !row.is_responsive,
            "nothing answered, so nothing is responsive"
        );
        assert_eq!(row.seconds_since_heartbeat, None);
        assert!(!row.heartbeat_parse_error);
    }

    #[test]
    fn an_unreadable_heartbeat_is_named_not_dropped() {
        let now = Utc::now();
        let heartbeat = read_heartbeat(Some("not-a-timestamp"), now);
        assert!(heartbeat.parse_error);
        let row = classify_health(&bot("quill", None), heartbeat);
        assert_eq!(row.liveness, "unknown");
        assert!(!row.is_responsive);
        assert!(row.heartbeat_parse_error);
    }

    #[test]
    fn only_a_fresh_heartbeat_is_healthy_and_responsive() {
        let fresh = row_for(&bot("quill", Some(0)));
        assert_eq!(fresh.liveness, "healthy");
        assert!(fresh.is_responsive);
        let old = row_for(&bot("quill", Some(2)));
        assert_eq!(old.liveness, "stale");
        assert!(old.lease_expired);
    }

    #[test]
    fn an_expired_lease_with_a_task_is_stalled_and_named() {
        let mut stalled = bot("quill", Some(600));
        stalled.heartbeat_task_id = Some("run-1".into());
        let row = row_for(&stalled);
        assert_eq!(row.liveness, "stalled");
        assert!(!row.is_responsive);
        let rows = vec![row];
        assert_eq!(health_summary(&rows).stalled, 1);
    }

    #[test]
    fn the_summary_is_counted_from_the_rows() {
        let idle: Vec<BotHealthRow> = (0..13)
            .map(|index| row_for(&bot(&format!("bot{index}"), None)))
            .collect();
        let summary = health_summary(&idle);
        assert_eq!(summary.total, 13);
        // A fleet that never heartbeated has no healthy member, and the
        // summary must say exactly what the rows say.
        assert_eq!(summary.healthy, 0);
        assert_eq!(summary.stalled, 0);
        assert_eq!(summary.dead, 0);
        assert_eq!(fleet_health_score(&summary), 0.0);
    }

    #[test]
    fn an_empty_fleet_does_not_score_perfect() {
        let summary = health_summary(&[]);
        assert_eq!(summary.total, 0);
        assert_ne!(fleet_health_score(&summary), 1.0);
        assert_eq!(fleet_health_score(&summary), 0.0);
    }

    #[test]
    fn the_paused_and_terminal_states_keep_their_own_words() {
        let now = Utc::now();
        let mut paused = bot("paused", Some(0));
        paused.paused = true;
        let row = classify_health(
            &paused,
            read_heartbeat(Some(now.to_rfc3339()).as_deref(), now),
        );
        assert_eq!(row.liveness, "paused");
        assert!(!row.is_responsive);

        let mut archived = bot("archived", Some(0));
        archived.state = BotState::Archived;
        archived.alive = false;
        let row = classify_health(
            &archived,
            read_heartbeat(Some(now.to_rfc3339()).as_deref(), now),
        );
        assert_eq!(row.liveness, "archived");
        assert!(!row.is_responsive);
    }

    fn bot_row(name: &str) -> phoenix_storage_surrealdb::BotRow {
        phoenix_storage_surrealdb::BotRow {
            id: format!("bot_{name}"),
            name: name.to_string(),
            display_name: None,
            role: "general".to_string(),
            state: "active".to_string(),
            model: None,
            soul: None,
            department: String::new(),
            capabilities: "[]".to_string(),
            toolsets: "[]".to_string(),
            skills: "[]".to_string(),
            budget: None,
            max_concurrency: 1,
            paused_reason: None,
            paused_at: None,
            last_heartbeat_at: None,
            heartbeat_task_id: None,
            heartbeat_details: None,
            version: 1,
            metadata: None,
            created_at: Utc::now().to_rfc3339(),
            updated_at: None,
            archived_at: None,
        }
    }

    fn rows(count: usize) -> Vec<phoenix_storage_surrealdb::BotRow> {
        (0..count)
            .map(|index| bot_row(&format!("bot{index}")))
            .collect()
    }

    #[test]
    fn a_short_read_is_complete_even_without_a_count() {
        assert!(!fleet_read_is_truncated(2, None, 4));
        let overview = health_overview_from_rows(rows(2), None, 4, false, Utc::now());
        assert!(!overview.truncated);
        assert_eq!(overview.summary.total, 2);
        assert_eq!(overview.bot_limit, 4);
    }

    #[test]
    fn a_full_page_without_a_count_discloses_the_cap() {
        let overview = health_overview_from_rows(rows(4), None, 4, false, Utc::now());
        assert!(
            overview.truncated,
            "a full page without a count cannot claim it read the whole fleet"
        );
        assert_eq!(overview.summary.total, 4);
        assert_eq!(overview.bot_limit, 4);
    }

    #[test]
    fn the_store_count_decides_whether_a_full_page_is_the_whole_fleet() {
        let complete = health_overview_from_rows(rows(4), Some(4), 4, false, Utc::now());
        assert!(
            !complete.truncated,
            "the count proves the page is everything"
        );

        let capped = health_overview_from_rows(rows(4), Some(9), 4, false, Utc::now());
        assert!(capped.truncated, "nine bots never fit in a four-row page");
        assert_eq!(
            capped.summary.total, 4,
            "the summary counts the rows that were read"
        );
    }

    #[test]
    fn the_kill_switch_position_is_carried_into_the_overview() {
        let overview = health_overview_from_rows(rows(1), Some(1), 4, true, Utc::now());
        assert!(overview.kill_switch);
        assert!(!overview.truncated);
    }
}

#[cfg(test)]
mod declaration_tests {
    use super::*;
    use crate::storage::projection::bot_json;
    use serde_json::json;

    /// A stored row whose declared lists are exactly the given JSON text.
    fn stored_row(
        role: &str,
        capabilities: &str,
        toolsets: &str,
        skills: &str,
    ) -> phoenix_storage_surrealdb::BotRow {
        phoenix_storage_surrealdb::BotRow {
            id: "bot_bare".to_string(),
            name: "bare".to_string(),
            display_name: None,
            role: role.to_string(),
            state: "active".to_string(),
            model: None,
            soul: None,
            department: String::new(),
            capabilities: capabilities.to_string(),
            toolsets: toolsets.to_string(),
            skills: skills.to_string(),
            budget: None,
            max_concurrency: 1,
            paused_reason: None,
            paused_at: None,
            last_heartbeat_at: None,
            heartbeat_task_id: None,
            heartbeat_details: None,
            version: 1,
            metadata: None,
            created_at: Utc::now().to_rfc3339(),
            updated_at: None,
            archived_at: None,
        }
    }

    #[test]
    fn an_empty_stored_declaration_projects_empty() {
        let row = stored_row("general", "[]", "[]", "[]");

        let profile = SurrealBotStore::to_domain_bot(row.clone());
        assert!(
            profile.capabilities.is_empty(),
            "a stored empty capability list is not the role preset: {:?}",
            profile.capabilities
        );
        assert!(
            profile.skills.is_empty(),
            "a stored empty skill list is not the role preset: {:?}",
            profile.skills
        );
        assert!(
            profile.toolsets.is_empty(),
            "no work toolset is appended to a declaration: {:?}",
            profile.toolsets
        );

        let projected = bot_json(&row);
        assert_eq!(projected["capabilities"], json!([]));
        assert_eq!(projected["skills"], json!([]));
        assert_eq!(projected["toolsets"], json!([]));
    }

    #[test]
    fn a_declaration_is_projected_verbatim() {
        let row = stored_row(
            "coder",
            r#"["research"]"#,
            r#"["filesystem"]"#,
            r#"["deep_research"]"#,
        );

        let profile = SurrealBotStore::to_domain_bot(row.clone());
        assert_eq!(profile.capabilities, vec!["research".to_string()]);
        assert_eq!(
            profile.toolsets,
            vec!["filesystem".to_string()],
            "the shared work surface is not part of a declaration"
        );
        assert_eq!(profile.skills, vec!["deep_research".to_string()]);

        let projected = bot_json(&row);
        assert_eq!(projected["capabilities"], json!(["research"]));
        assert_eq!(projected["toolsets"], json!(["filesystem"]));
        assert_eq!(projected["skills"], json!(["deep_research"]));
    }

    #[test]
    fn the_role_preset_is_a_suggestion_never_a_declaration() {
        let row = stored_row("coder", "[]", "[]", "[]");
        let projected = bot_json(&row);
        assert_eq!(projected["capabilities"], json!([]));
        let suggested = projected["suggested_capabilities"].as_array();
        assert!(
            suggested.is_some_and(|values| values.iter().any(|value| value == "code_generation")),
            "the role preset is still offered, under its own key: {}",
            projected["suggested_capabilities"]
        );
    }

    #[test]
    fn saving_the_projected_declaration_does_not_gain_preset_entries() {
        // The capability editor baselines on the projected declared set and
        // its save writes exactly that set back (PUT /capabilities).
        let mut row = stored_row("coder", "[]", "[]", "[]");
        let projected = bot_json(&row);
        row.capabilities = projected["capabilities"].to_string();
        row.toolsets = projected["toolsets"].to_string();
        row.skills = projected["skills"].to_string();

        let reloaded = SurrealBotStore::to_domain_bot(row.clone());
        assert_eq!(
            reloaded.capabilities,
            Vec::<String>::new(),
            "a save of the projected declaration must not gain preset entries"
        );
        assert!(reloaded.toolsets.is_empty());
        assert!(reloaded.skills.is_empty());
        assert_eq!(bot_json(&row)["capabilities"], json!([]));
    }
}
