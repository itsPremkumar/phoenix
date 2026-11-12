//! Channels shim — the outbound-notification surfaces the brain calls.
//!
//! The interactive channel backends (Discord/Telegram/Slack long-running
//! clients) were deliberately not ported ("not ported, by request"); what
//! remains is the structural surface the rest of the brain consumes:
//! the [`ChannelManager`] handle the agent builder wires, the
//! [`target_resolver::TargetResolution`] trait the tool context exposes as
//! `world`, the pure message-shaping helpers, and the Telegram topic store
//! backed by the brain's SurrealDB datastore.

pub mod discord;
pub mod question_common;
pub mod slack;
pub mod target_resolver;
pub mod telegram;

pub use target_resolver::TargetResolution;

use uuid::Uuid;

/// The channel-manager handle the host wires into an agent builder.
///
/// The interactive surfaces live behind the `channels` feature; without it
/// the manager still answers ownership questions with `Unknown`, which is
/// exactly what an installation without a live channel surface should say.
#[derive(Clone, Default)]
pub struct ChannelManager;

impl ChannelManager {
    /// The Telegram view of this manager.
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
