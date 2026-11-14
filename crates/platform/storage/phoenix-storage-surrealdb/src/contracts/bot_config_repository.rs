//! Owner-scoped bot model overrides and named routine repository contract.

use crate::{BotModelConfigRow, BotRoutineRow};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait BotConfigRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotConfigRepository>;
    async fn get_model_config(&self, bot_name: &str) -> Result<Option<BotModelConfigRow>>;
    async fn set_model_config(&self, row: &BotModelConfigRow) -> Result<()>;
    async fn delete_model_config(&self, bot_name: &str) -> Result<bool>;
    async fn insert_routine(&self, row: &BotRoutineRow) -> Result<()>;
    async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutineRow>>;
    async fn delete_routine(&self, bot_name: &str, name: &str) -> Result<bool>;
    /// Record that a routine ran: bump its run counter and stamp the time.
    /// A routine that has never run gains its first run marker.
    async fn mark_routine_run(&self, bot_name: &str, name: &str, ran_at: &str) -> Result<()>;
}
