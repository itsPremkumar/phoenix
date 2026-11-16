pub mod discord;
pub mod question_common;
pub mod slack;
pub mod target_resolver;
pub mod telegram;

pub use target_resolver::TargetResolution;

use uuid::Uuid;

#[derive(Clone, Default)]
pub struct ChannelManager;

impl ChannelManager {
    pub fn telegram(&self) -> telegram::TelegramView {
        telegram::TelegramView
    }
}

#[async_trait::async_trait]
impl target_resolver::TargetResolution for ChannelManager {
    async fn telegram_chat_topics(
        &self,
        chat_id: i64,
    ) -> Result<Option<Vec<String>>, String> {
        telegram::chat_topics(chat_id).await
    }
}
