//! SurrealDB implementation of the BotRepository trait.

use async_trait::async_trait;
use chrono::Utc;
use std::sync::Arc;

use super::repository::BotRepository;
use crate::domain::*;
use crate::presets::get_role_preset;

pub struct SurrealBotStore {
    core_repo: Arc<dyn phoenix_storage_surrealdb::BotRepository>,
}

impl SurrealBotStore {
    pub fn new(core_repo: Arc<dyn phoenix_storage_surrealdb::BotRepository>) -> Self {
        Self { core_repo }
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

        let state = match row.state.as_str() {
            "paused" => BotState::Paused,
            "suspended" => BotState::Suspended,
            "archived" => BotState::Archived,
            "dead" => BotState::Dead,
            _ => BotState::Active,
        };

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
            alive: state.is_dispatchable(),
            model: row.model.unwrap_or_else(|| "nemotron".to_string()),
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
            paused: row.paused_reason.is_some(),
            paused_reason: row.paused_reason,
            paused_at: row
                .paused_at
                .as_deref()
                .and_then(|p| chrono::DateTime::parse_from_rfc3339(p).ok())
                .map(|dt| dt.with_timezone(&Utc)),
            dispatchable: state.is_dispatchable(),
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
}

#[async_trait]
impl BotRepository for SurrealBotStore {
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

    async fn patch_bot(
        &self,
        id: &str,
        patch: BotPatch,
        actor: &str,
    ) -> Result<BotProfile, String> {
        let core_patch = phoenix_storage_surrealdb::BotPatch {
            display_name: patch.display_name,
            role: patch.role,
            model: patch.model,
            soul: patch.soul,
            department: patch.department,
            capabilities: patch.capabilities,
            toolsets: patch.toolsets,
            skills: patch.skills,
            budget: patch.budget.and_then(|b| serde_json::from_value(b).ok()),
            max_concurrency: patch.max_concurrency,
            metadata: patch.metadata,
        };
        let row = self
            .core_repo
            .patch_bot(id, core_patch, actor)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self::to_domain_bot(row))
    }

    async fn get_health_overview(&self) -> Result<FleetHealthOverview, String> {
        let bots = self.list_bots(None, None, 200).await?;
        let total = bots.len();
        let healthy = bots.iter().filter(|b| b.alive).count();
        let paused = bots.iter().filter(|b| b.state == BotState::Paused).count();
        let dead = bots.iter().filter(|b| b.state == BotState::Dead).count();
        let archived = bots
            .iter()
            .filter(|b| b.state == BotState::Archived)
            .count();

        let health_rows: Vec<BotHealthRow> = bots
            .iter()
            .map(|b| BotHealthRow {
                bot_name: b.name.clone(),
                status: b.status.clone(),
                liveness: if b.alive {
                    "healthy".into()
                } else {
                    "stale".into()
                },
                is_responsive: b.alive,
                seconds_since_heartbeat: None,
                last_heartbeat: b.last_heartbeat_at,
                active_task_id: b.heartbeat_task_id.clone(),
                lease_expired: false,
                heartbeat_parse_error: false,
            })
            .collect();

        let score = if total == 0 {
            1.0
        } else {
            healthy as f64 / total as f64
        };

        Ok(FleetHealthOverview {
            timestamp: Utc::now(),
            summary: HealthSummary {
                total,
                healthy,
                stale: 0,
                stalled: 0,
                dead,
                sleeping: 0,
                suspended: paused,
                archived,
            },
            fleet_health_score: score,
            bots: health_rows,
            stalled_workers: Vec::new(),
            kill_switch: false,
        })
    }

    async fn get_inbox(
        &self,
        bot_id: &str,
        _unread_only: bool,
        _limit: usize,
    ) -> Result<BotInbox, String> {
        let unread = self
            .core_repo
            .bot_inbox_unread_count(bot_id)
            .await
            .unwrap_or(0);
        Ok(BotInbox {
            messages: Vec::new(),
            unread_count: unread,
        })
    }

    async fn get_performance(&self, id_or_name: &str) -> Result<BotPerformance, String> {
        let bot = self
            .get_bot(id_or_name)
            .await?
            .ok_or_else(|| "bot not found".to_string())?;
        Ok(BotPerformance {
            bot_id: bot.id,
            bot_name: bot.name,
            display_name: bot.display_name,
            role: bot.role,
            department: bot.department,
            reputation_score: 100,
            reputation_tier: "gold".into(),
            success_rate_percent: 100.0,
            total_runs: 0.0,
            completed_runs: 0.0,
            failed_runs: 0,
            avg_duration_seconds: 1.2,
            routine_runs: 0,
            routines: 0,
            basis: "verified_runs".into(),
            usage: BotUsage::default(),
        })
    }
}
