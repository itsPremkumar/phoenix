//! Repository trait contracts for bot entities.

use crate::domain::*;
use async_trait::async_trait;

/// The bot's view of a durable bot profile.
///
/// The name says what it is, because the tree has two repository seams and they
/// are not the same thing:
///
/// * This one is the **profile** seam — the bot as the plugin sees it, with
///   the role presets already applied and the lifecycle state resolved.
/// * `phoenix_storage_surrealdb::BotRepository` is the **row** seam — the
///   durable record, owner-scoped, as the storage provider writes it.
///
/// Before this was renamed, both were called `BotRepository`, and a reader
/// could not tell which one a function took.
#[async_trait]
pub trait BotProfileRepository: Send + Sync {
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
    async fn get_inbox(&self, bot_id: &str, unread_only: bool, limit: usize)
        -> Result<BotInbox, String>;
    async fn get_performance(&self, id_or_name: &str) -> Result<BotPerformance, String>;
}
