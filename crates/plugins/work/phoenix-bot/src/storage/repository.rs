//! Repository trait contracts for bot entities.

use crate::domain::*;
use async_trait::async_trait;

#[async_trait]
pub trait BotRepository: Send + Sync {
    async fn get_bot(&self, id_or_name: &str) -> Result<Option<BotProfile>, String>;
    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotProfile>, String>;
    async fn patch_bot(&self, id: &str, patch: BotPatch, actor: &str)
        -> Result<BotProfile, String>;
    async fn get_health_overview(&self) -> Result<FleetHealthOverview, String>;
    async fn get_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<BotInbox, String>;
    async fn get_performance(&self, id_or_name: &str) -> Result<BotPerformance, String>;
}
