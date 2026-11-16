use crate::domain::*;
use async_trait::async_trait;

#[async_trait]
pub trait BotProfileRepository: Send + Sync {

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
}
