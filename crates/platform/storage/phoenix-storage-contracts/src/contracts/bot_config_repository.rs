use crate::{BotModelConfigRow, BotRoutineRow, BotSettingsRow};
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
    async fn get_routine(&self, bot_name: &str, name: &str) -> Result<Option<BotRoutineRow>>;
    async fn update_routine(&self, row: &BotRoutineRow) -> Result<bool>;
    async fn delete_routine(&self, bot_name: &str, name: &str) -> Result<bool>;
    async fn mark_routine_run(&self, bot_name: &str, name: &str, ran_at: &str) -> Result<()>;

    /// Every stored settings section for one bot, ordered by section name.
    async fn list_bot_settings(&self, bot_name: &str) -> Result<Vec<BotSettingsRow>>;
    /// One stored settings section, or `None` when the bot never wrote it.
    async fn get_bot_setting(
        &self,
        bot_name: &str,
        section: &str,
    ) -> Result<Option<BotSettingsRow>>;
    /// Store one section. `expected_version` is the optimistic-concurrency
    /// token the caller last read; a stale token is rejected with
    /// `PhoenixError::Conflict`. `None` still bumps the version but skips the
    /// caller-supplied check.
    async fn put_bot_setting(
        &self,
        bot_name: &str,
        bot_id: &str,
        section: &str,
        value: &serde_json::Value,
        expected_version: Option<i64>,
    ) -> Result<BotSettingsRow>;
}
