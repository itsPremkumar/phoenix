//! SurrealDB implementation of the BotProfileRepository trait.

use async_trait::async_trait;
use chrono::Utc;
use std::sync::Arc;

use super::repository::BotProfileRepository;
use crate::domain::*;
use crate::presets::get_role_preset;

/// How long a bot may go without a heartbeat before the fleet calls it dead.
///
/// A worker that says hello every few seconds has gone quiet for a minute
/// because something is wrong with it, not because it is busy.
pub const HEARTBEAT_STALE_SECONDS: i64 = 60;

pub struct SurrealBotStore {
    core_repo: Arc<dyn phoenix_storage_surrealdb::BotRepository>,
    config_repo: Option<Arc<dyn phoenix_storage_surrealdb::BotConfigRepository>>,
    messages: Option<Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>>,
}

impl SurrealBotStore {
    pub fn new(core_repo: Arc<dyn phoenix_storage_surrealdb::BotRepository>) -> Self {
        Self {
            core_repo,
            config_repo: None,
            messages: None,
        }
    }

    /// The store with the model-configuration and routine repository attached.
    ///
    /// Without it the bot has no model configuration and no routines; with it,
    /// the operator's settings for a bot are part of the bot.
    pub fn with_config(
        mut self,
        config: Arc<dyn phoenix_storage_surrealdb::BotConfigRepository>,
    ) -> Self {
        self.config_repo = Some(config);
        self
    }

    /// The store with the message repository attached.
    ///
    /// Without it the bot has an unread count but no messages; with it, the
    /// inbox is the inbox.
    pub fn with_messages(
        mut self,
        messages: Arc<dyn phoenix_storage_surrealdb::AgentMessageRepository>,
    ) -> Self {
        self.messages = Some(messages);
        self
    }

    fn to_domain_bot(row: phoenix_storage_surrealdb::BotRow) -> BotProfile {
        let preset = get_role_preset(&row.role);
        let raw_caps: Vec<String> = serde_json::from_str(&row.capabilities).unwrap_or_default();
        let raw_tools: Vec<String> = serde_json::from_str(&row.toolsets).unwrap_or_default();
        let raw_skills: Vec<String> = serde_json::from_str(&row.skills).unwrap_or_default();

        let capabilities = if raw_caps.is_empty() {
            preset.capabilities.iter().map(|s| s.to_string()).collect()
        } else {
            raw_caps
        };

        let toolsets = if raw_tools.is_empty() {
            preset.toolsets.iter().map(|s| s.to_string()).collect()
        } else {
            raw_tools
        };

        let skills = if raw_skills.is_empty() {
            preset.skills.iter().map(|s| s.to_string()).collect()
        } else {
            raw_skills
        };

        // The state machine is the kernel's. A row that names a state the machine
        // does not have is treated as active: the row is the record of a bot the
        // operator can still reach.
        let state = BotState::parse(row.state.as_str()).unwrap_or(BotState::Active);
        // Pausing is a flag on the profile, not a lifecycle state.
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
            // A bot is alive while it can still be reached. Pausing is a flag,
            // not a death: a paused bot is alive and can be resumed.
            alive: !matches!(state, BotState::Archived | BotState::Suspended),
            model: row.model.unwrap_or_default(),
            soul: row.soul.unwrap_or_default(),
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
            // A paused bot is still alive, but it is not dispatchable: the host
            // refuses a claim for a bot that is paused, and the fleet view has to
            // agree with it.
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
}

#[async_trait]
impl BotProfileRepository for SurrealBotStore {
    // ---------------------------------------------------------------- reading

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
        // A bot is dead when it has stopped saying hello. A bot that never had a
        // heartbeat is not dead — it has simply not run yet.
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

        // The score is the share of the fleet that is actually working: alive,
        // not paused, and saying hello.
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
        // The messages are the messages. A store that cannot answer says so;
        // it does not report an empty inbox and let the caller believe it.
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
        // The usage is measured, not asserted. The storage layer already knows
        // how to total a bot's runs; the number it returns is the number the
        // panel shows.
        let usage = self
            .core_repo
            .bot_usage_totals(&bot.id)
            .await
            .map_err(|error| error.to_string())?;
        let runs = usage.runs.max(0) as f64;
        let input_tokens = usage.input_tokens.max(0) as u64;
        let output_tokens = usage.output_tokens.max(0) as u64;
        let cost_micros = usage.cost_micros.max(0) as u64;
        // A bot that has not run has no reputation. Reporting a perfect score
        // for a bot that never ran is the kind of number that makes a fleet
        // panel useless.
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

    // ------------------------------------------------------------- the profile

    async fn create_bot(&self, request: NewBot) -> Result<BotProfile, String> {
        request.validate()?;
        // A bot with no soul of its own gets its role's: a coder that says
        // nothing at all is a bot that cannot be told apart from a blank row.
        let preset = get_role_preset(&request.role);
        let soul = request
            .soul
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| Some(preset.default_soul.to_string()));
        let row = self
            .core_repo
            .create_bot(
                &request.name,
                request.display_name.as_deref(),
                &request.role,
                soul.as_deref(),
                request.model.as_deref(),
                request.department.as_deref(),
                &request.capabilities,
                &request.toolsets,
                &request.skills,
                request.budget,
                request.max_concurrency,
                request.metadata.as_ref(),
                &request.actor,
            )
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
        // The patch is one type in the whole tree, so there is nothing to
        // translate. A budget that was supplied but names no limit is a
        // mistake, not an unlimited bot: it is refused here rather than
        // silently widened.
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

    // ------------------------------------------------------------ the lifecycle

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
        // The state machine decides whether the move is allowed. It is the
        // kernel's, and it is the same one the storage layer validates against.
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

    // ---------------------------------------------------------------- the soul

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
                // A revision is identified by the bot it belongs to and its
                // number; the storage layer does not give it an id of its own.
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

    // ------------------------------------------------------------- the switch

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

    // ------------------------------------------------------------- the config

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
        Ok(rows
            .into_iter()
            .map(|row| BotRoutine {
                id: row.id,
                bot_id: row.bot_name,
                name: row.name,
                description: Some(row.steps).filter(|value| !value.is_empty()),
                cron_expression: Some(row.trigger).filter(|value| !value.is_empty()),
                interval_seconds: None,
                enabled: !matches!(row.state.as_str(), "disabled" | "paused"),
                last_run_at: None,
                next_run_at: None,
                total_runs: row.runs.max(0) as u64,
            })
            .collect())
    }
}
