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
    // ---------------------------------------------------------------- reading

    async fn get_bot(&self, id_or_name: &str) -> Result<Option<BotProfile>, String>;
    async fn list_bots(
        &self,
        state: Option<&str>,
        department: Option<&str>,
        limit: usize,
    ) -> Result<Vec<BotProfile>, String>;
    async fn get_health_overview(&self) -> Result<FleetHealthOverview, String>;
    async fn get_inbox(
        &self,
        bot_id: &str,
        unread_only: bool,
        limit: usize,
    ) -> Result<BotInbox, String>;
    async fn get_performance(&self, id_or_name: &str) -> Result<BotPerformance, String>;

    // ------------------------------------------------------------- the profile

    async fn create_bot(&self, request: NewBot) -> Result<BotProfile, String>;
    async fn patch_bot(
        &self,
        id: &str,
        patch: BotPatch,
        actor: &str,
    ) -> Result<BotProfile, String>;

    // ------------------------------------------------------------ the lifecycle

    /// Pause a bot: it keeps its profile, and it stops being given work.
    async fn pause_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BotProfile, String>;
    /// Resume a paused bot.
    async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotProfile, String>;
    /// Wake a sleeping bot.
    async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotProfile, String>;
    /// Archive a bot: it is finished, and it keeps its history.
    async fn archive_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BotProfile, String>;
    /// Delete a bot outright, with its model config and routines. Returns
    /// whether a profile row was removed.
    async fn delete_bot(&self, id: &str, actor: &str) -> Result<bool, String>;
    /// Move a bot to another state, if the state machine allows it.
    async fn transition_bot(
        &self,
        id: &str,
        target: BotState,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<BotProfile, String>;
    /// Record that a bot reported in.
    async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> Result<BotProfile, String>;
    /// What has happened to a bot.
    async fn list_events(&self, bot_id: &str, limit: usize) -> Result<Vec<BotEvent>, String>;

    // ---------------------------------------------------------------- the soul

    /// The soul a bot has had, newest first.
    async fn list_soul_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<ProfileRevision>, String>;

    // ------------------------------------------------------------- the switch

    /// Whether the fleet's kill switch is engaged.
    async fn get_kill_switch(&self) -> Result<KillSwitchState, String>;
    /// Engage or release the fleet's kill switch.
    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchState, String>;

    // ------------------------------------------------------------- the config

    /// The operator's model configuration for a bot.
    async fn get_model_config(
        &self,
        bot_name: &str,
    ) -> Result<Option<BotModelConfig>, String>;
    /// Set the operator's model configuration for a bot.
    async fn set_model_config(&self, config: BotModelConfig) -> Result<BotModelConfig, String>;
    /// Remove the operator's model configuration for a bot.
    async fn clear_model_config(&self, bot_name: &str) -> Result<bool, String>;
    /// The routines a bot runs.
    async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutine>, String>;
}
