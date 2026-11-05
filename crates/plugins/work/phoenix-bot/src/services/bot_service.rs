//! Core bot service coordinating repository calls, capabilities, and health.

use crate::domain::*;
use crate::storage::BotRepository;
use std::sync::Arc;

#[derive(Clone)]
pub struct BotService {
    repo: Arc<dyn BotRepository>,
}

impl BotService {
    pub fn new(repo: Arc<dyn BotRepository>) -> Self {
        Self { repo }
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

    pub async fn patch_bot(
        &self,
        id: &str,
        patch: BotPatch,
        actor: &str,
    ) -> Result<BotProfile, String> {
        self.repo.patch_bot(id, patch, actor).await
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
        Ok(CapabilityScope {
            bot: bot.name.clone(),
            bot_id: bot.id.clone(),
            capabilities: bot.capabilities.clone(),
            requested_capabilities: bot.capabilities.clone(),
            effective_capabilities: bot.capabilities.clone(),
            denied_capabilities: Vec::new(),
            demoted_capabilities: Vec::new(),
            known_capabilities: vec![
                KnownCapability {
                    name: "search".into(),
                    rank: 1,
                },
                KnownCapability {
                    name: "summarise".into(),
                    rank: 1,
                },
                KnownCapability {
                    name: "write".into(),
                    rank: 2,
                },
                KnownCapability {
                    name: "test".into(),
                    rank: 2,
                },
                KnownCapability {
                    name: "review".into(),
                    rank: 3,
                },
            ],
            toolsets: bot.toolsets.clone(),
            skills: bot.skills.clone(),
            declared: DeclaredScope {
                toolsets: bot.toolsets,
                skills: bot.skills,
                mcp_servers: Vec::new(),
                memory_scope: "workspace".into(),
                model: bot.model,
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
}
