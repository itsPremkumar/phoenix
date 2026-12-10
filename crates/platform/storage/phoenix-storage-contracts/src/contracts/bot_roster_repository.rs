use crate::{BotRosterRow, BotSectionRow};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

/// Owner-scoped presentation state for the agent workspace: the user's
/// sections and one typed roster row per bot.
#[async_trait]
pub trait BotRosterRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRosterRepository>;
    async fn list_sections(&self) -> Result<Vec<BotSectionRow>>;
    async fn upsert_section(&self, row: &BotSectionRow) -> Result<()>;
    async fn delete_section(&self, id: &str) -> Result<bool>;
    async fn list_roster(&self) -> Result<Vec<BotRosterRow>>;
    async fn get_roster(&self, bot_name: &str) -> Result<Option<BotRosterRow>>;
    async fn upsert_roster(&self, row: &BotRosterRow) -> Result<()>;
    async fn set_default(&self, bot_name: &str) -> Result<()>;
}
