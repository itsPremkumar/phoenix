//! Backend-neutral persistence contract for bot model settings and routines.

use crate::{BotModelConfigRow, BotRoutineRow, Store};
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait BotConfigRepository: Send + Sync {
    async fn get_model_config(&self, bot_name: &str) -> Result<Option<BotModelConfigRow>>;
    async fn set_model_config(&self, row: &BotModelConfigRow) -> Result<()>;
    async fn delete_model_config(&self, bot_name: &str) -> Result<bool>;
    async fn insert_routine(&self, row: &BotRoutineRow) -> Result<()>;
    async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutineRow>>;
    async fn delete_routine(&self, bot_name: &str, name: &str) -> Result<bool>;
}

#[async_trait]
impl BotConfigRepository for Store {
    async fn get_model_config(&self, bot_name: &str) -> Result<Option<BotModelConfigRow>> {
        Store::get_bot_model_config(self, bot_name).await
    }
    async fn set_model_config(&self, row: &BotModelConfigRow) -> Result<()> {
        Store::set_bot_model_config(self, row).await
    }
    async fn delete_model_config(&self, bot_name: &str) -> Result<bool> {
        Store::delete_bot_model_config(self, bot_name).await
    }
    async fn insert_routine(&self, row: &BotRoutineRow) -> Result<()> {
        Store::insert_bot_routine(self, row).await
    }
    async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutineRow>> {
        Store::list_bot_routines(self, bot_name).await
    }
    async fn delete_routine(&self, bot_name: &str, name: &str) -> Result<bool> {
        Store::delete_bot_routine(self, bot_name, name).await
    }
}
