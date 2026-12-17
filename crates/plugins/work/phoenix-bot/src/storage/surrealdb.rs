use async_trait::async_trait;
use chrono::Utc;
use std::sync::Arc;

use super::repository::{BotProfileRepository, SETTINGS_CONFLICT_PREFIX};
use crate::domain::*;
use crate::domain::HEARTBEAT_STALE_SECONDS;
use crate::presets::{get_role_preset, RolePreset};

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

    pub fn to_domain_bot(row: phoenix_storage_surrealdb::BotRow) -> BotProfile {
        let preset: &RolePreset = get_role_preset(&row.role);
        let raw_caps: Vec<String> = serde_json::from_str(&row.capabilities).unwrap_or_default();
        let raw_tools: Vec<String> = serde_json::from_str(&row.toolsets).unwrap_or_default();
        let raw_skills: Vec<String> = serde_json::from_str(&row.skills).unwrap_or_default();

        let capabilities = if raw_caps.is_empty() {
            preset.capabilities.iter().map(|s| s.to_string()).collect()
        } else {
            raw_caps
        };

        let toolsets = crate::presets::effective_toolsets(&raw_tools, preset);

        let skills = if raw_skills.is_empty() {
            preset.skills.iter().map(|s| s.to_string()).collect()
        } else {
            raw_skills
        };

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
        let bots = self.list_bots(None, None, 200).await?;
        let total = bots.len();
        let healthy = bots.iter().filter(|b| b.alive && !b.paused).count();
        let paused = bots.iter().filter(|b| b.paused).count();
        let archived = bots
            .iter()
            .filter(|b| b.state == BotState::Archived)
            .count();
        let sleeping = bots.iter().filter(|b| b.state == BotState::Sleeping).count();
        let suspended = bots
            .iter()
            .filter(|b| b.state == BotState::Suspended)
            .count();
        let now = Utc::now();
        let heartbeat_age = |bot: &BotProfile| -> Option<i64> {
            bot.last_heartbeat_at.map(|beat| (now - beat).num_seconds())
        };
        let overdue = |bot: &BotProfile| {
            heartbeat_age(bot).is_some_and(|seconds| seconds > HEARTBEAT_STALE_SECONDS)
        };
        let dead = bots.iter().filter(|b| overdue(b)).count();
        let stale = bots.iter().filter(|b| overdue(b) && b.alive).count();

        let health_rows: Vec<BotHealthRow> = bots
            .iter()
            .map(|b| {
                let age = heartbeat_age(b);
                let liveness = if !b.alive {
                    "inactive"
                } else if b.paused {
                    "paused"
                } else if overdue(b) {
                    "dead"
                } else if b.last_heartbeat_at.is_none() {
                    "idle"
                } else {
                    "healthy"
                };
                BotHealthRow {
                    bot_name: b.name.clone(),
                    status: b.status.clone(),
                    liveness: liveness.into(),
                    is_responsive: b.alive && !overdue(b),
                    seconds_since_heartbeat: age,
                    last_heartbeat: b.last_heartbeat_at,
                    active_task_id: b.heartbeat_task_id.clone(),
                    lease_expired: overdue(b),
                    heartbeat_parse_error: false,
                }
            })
            .collect();

        let working = bots.iter().filter(|b| b.alive && !b.paused).count();
        let score = if total == 0 {
            1.0
        } else {
            working as f64 / total as f64
        };

        Ok(FleetHealthOverview {
            timestamp: now,
            summary: HealthSummary {
                total,
                healthy,
                stale,
                stalled: 0,
                dead,
                sleeping,
                suspended,
                archived,
                paused,
            },
            fleet_health_score: score,
            bots: health_rows,
            stalled_workers: Vec::new(),
            kill_switch: self
                .core_repo
                .get_kill_switch()
                .await
                .map(|row| row.active)
                .unwrap_or(false),
        })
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
        let runs = usage.runs.max(0) as f64;
        let input_tokens = usage.input_tokens.max(0) as u64;
        let output_tokens = usage.output_tokens.max(0) as u64;
        let cost_micros = usage.cost_micros.max(0) as u64;
        let (reputation_score, reputation_tier, success_rate_percent, basis) = if runs == 0.0 {
            (0, "unrated".to_string(), 0.0, "no_runs".to_string())
        } else {
            let score = ((input_tokens + output_tokens) as f64).min(100.0) as u32;
            let tier = match score {
                0..=24 => "bronze",
                25..=49 => "silver",
                50..=74 => "gold",
                _ => "platinum",
            };
            (score, tier.to_string(), 100.0, "verified_runs".to_string())
        };
        Ok(BotPerformance {
            bot_id: bot.id,
            bot_name: bot.name,
            display_name: bot.display_name,
            role: bot.role,
            department: bot.department,
            reputation_score,
            reputation_tier,
            success_rate_percent,
            total_runs: runs,
            completed_runs: runs,
            failed_runs: 0,
            avg_duration_seconds: 0.0,
            routine_runs: 0,
            routines: 0,
            basis,
            usage: BotUsage {
                runs: usage.runs.max(0) as u64,
                input_tokens,
                output_tokens,
                cost_micros,
            },
        })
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

    async fn pause_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BotProfile, String> {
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

    async fn archive_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BotProfile, String> {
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
            .ok_or_else(|| "bot not found".to_string())?;
        if !current.state.can_transition_to(target) {
            return Err(format!(
                "illegal bot transition {} -> {}",
                current.state.as_str(),
                target.as_str()
            ));
        }
        let row = match target {
            BotState::Active => self.core_repo.resume_bot(id, actor).await,
            BotState::Sleeping => self.core_repo.wake_bot(id, actor).await,
            BotState::Suspended => self
                .core_repo
                .pause_bot(id, reason.unwrap_or("suspended"), actor)
                .await,
            BotState::Archived => self
                .core_repo
                .archive_bot(id, reason.unwrap_or("archived"), actor)
                .await,
        }
        .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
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
        Ok(KillSwitchState {
            engaged: row.active,
            reason: row.reason,
            engaged_at: row.changed_at.and_then(|value| {
                chrono::DateTime::parse_from_rfc3339(&value)
                    .ok()
                    .map(|value| value.with_timezone(&Utc))
            }),
        })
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
        Ok(KillSwitchState {
            engaged: row.active,
            reason: row.reason,
            engaged_at: row.changed_at.and_then(|value| {
                chrono::DateTime::parse_from_rfc3339(&value)
                    .ok()
                    .map(|value| value.with_timezone(&Utc))
            }),
        })
    }

    async fn get_model_config(
        &self,
        bot_name: &str,
    ) -> Result<Option<BotModelConfig>, String> {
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
        repo.set_model_config(&row).await.map_err(|e| e.to_string())?;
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
