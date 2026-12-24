use crate::domain::*;
use async_trait::async_trait;
use phoenix_storage_surrealdb::{BotRosterRow, BotRoutineRow, BotSectionRow, BotSettingsRow};
use std::sync::Arc;

/// Prefix a settings-store conflict carries across the `String`-error trait
/// boundary. The real repository rejects a stale optimistic-concurrency token
/// with `PhoenixError::Conflict`, whose message already starts with
/// `conflict: `; the service maps the prefix back to its typed conflict.
pub const SETTINGS_CONFLICT_PREFIX: &str = "conflict: ";

#[async_trait]
pub trait BotProfileRepository: Send + Sync {

    /// A view of this repository bound to one owner scope.
    ///
    /// Every read, update and delete through the returned repository filters
    /// by that owner, so another owner's bot is indistinguishable from a
    /// missing one. The storage already carries the owner column; this only
    /// selects it.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotProfileRepository>;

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

    async fn create_bot(&self, request: NewBot) -> Result<BotProfile, String>;
    async fn patch_bot(
        &self,
        id: &str,
        patch: BotPatch,
        actor: &str,
    ) -> Result<BotProfile, String>;

    async fn pause_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BotProfile, String>;
    async fn resume_bot(&self, id: &str, actor: &str) -> Result<BotProfile, String>;
    async fn wake_bot(&self, id: &str, actor: &str) -> Result<BotProfile, String>;
    async fn archive_bot(
        &self,
        id: &str,
        reason: &str,
        actor: &str,
    ) -> Result<BotProfile, String>;
    async fn delete_bot(&self, id: &str, actor: &str) -> Result<bool, String>;
    async fn transition_bot(
        &self,
        id: &str,
        target: BotState,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<BotProfile, String>;
    async fn heartbeat_bot(
        &self,
        id: &str,
        task_id: Option<&str>,
        details: Option<&str>,
    ) -> Result<BotProfile, String>;
    async fn list_events(&self, bot_id: &str, limit: usize) -> Result<Vec<BotEvent>, String>;

    async fn list_soul_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<ProfileRevision>, String>;

    async fn get_kill_switch(&self) -> Result<KillSwitchState, String>;
    async fn set_kill_switch(
        &self,
        active: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<KillSwitchState, String>;

    async fn get_model_config(
        &self,
        bot_name: &str,
    ) -> Result<Option<BotModelConfig>, String>;
    async fn set_model_config(&self, config: BotModelConfig) -> Result<BotModelConfig, String>;
    async fn clear_model_config(&self, bot_name: &str) -> Result<bool, String>;
    async fn list_routines(&self, bot_name: &str) -> Result<Vec<BotRoutine>, String>;
    /// Store one routine row and answer with the routine as it was stored.
    /// The caller owns validation; the row is the durable shape.
    async fn insert_routine(&self, row: BotRoutineRow) -> Result<BotRoutine, String>;

    /// Every stored settings section for one bot, ordered by section name.
    async fn list_bot_settings(&self, bot_name: &str) -> Result<Vec<BotSettingsRow>, String>;
    /// One stored settings section, or `None` when the bot never wrote it.
    async fn get_bot_setting(
        &self,
        bot_name: &str,
        section: &str,
    ) -> Result<Option<BotSettingsRow>, String>;
    /// Store one section. A stale `expected_version` is a conflict, never a
    /// silent overwrite.
    async fn put_bot_setting(
        &self,
        bot_name: &str,
        bot_id: &str,
        section: &str,
        value: &serde_json::Value,
        expected_version: Option<i64>,
    ) -> Result<BotSettingsRow, String>;

    /// Every roster row for the calling owner.
    async fn list_roster(&self) -> Result<Vec<BotRosterRow>, String>;
    /// One bot's roster row, or `None` when it was never customized.
    async fn get_roster(&self, bot_name: &str) -> Result<Option<BotRosterRow>, String>;
    /// Store one roster row, upserted by bot name.
    async fn upsert_roster(&self, row: &BotRosterRow) -> Result<(), String>;
    /// Make one bot the only default in the calling owner's roster.
    async fn set_default_roster(&self, bot_name: &str) -> Result<(), String>;
    /// Every section for the calling owner, ordered by sort order.
    async fn list_sections(&self) -> Result<Vec<BotSectionRow>, String>;
    /// Store one section, keyed by its name.
    async fn upsert_section(&self, row: &BotSectionRow) -> Result<(), String>;
    /// Delete one section by id; `true` when a row was removed.
    async fn delete_section(&self, id: &str) -> Result<bool, String>;
}
