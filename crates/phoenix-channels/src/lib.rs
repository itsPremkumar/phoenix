//! The messaging channels: the manager, the adapters and the delivery outbox.
//!
//! A channel is a way for a person to reach the agent when they are not sitting in the
//! browser. The important design decision is that **a channel conversation is a Phoenix
//! thread**: the same history, the same tools, the same budget and the same approval
//! rules apply whether the operator typed into a tab or spoke into a chat. A channel is
//! not a second agent; it is another front door to the same one.
//!
//! # The rules a channel must honour
//!
//! * **An allowlist is not optional.** A message from a principal who is not on the list
//!   is dropped **silently** — no thread, no run, no reply, and nothing that tells the
//!   sender it was rejected. A rejection notice is an oracle: it tells a stranger that
//!   the bot is there.
//! * **A group needs a filter.** In a group the bot should answer when it is mentioned,
//!   not every message. The [`RespondTo`] filter decides, and it is configurable per
//!   chat.
//! * **A delivery is idempotent.** Every outbound message carries a key. A retry after a
//!   timeout must not deliver the same message twice, so the outbox refuses to enqueue
//!   the same key twice.
//! * **A failure stays visible.** A message that could not be delivered stays in the
//!   outbox with its error. It is never dropped silently.
//! * **One turn at a time.** A second message that arrives while a turn is running is
//!   queued, not interleaved into the running turn.

pub mod adapters;
pub mod discord_slack;
pub mod governor;
pub mod manager;
pub mod relay;
pub mod router;
pub mod telegram;

pub use governor::{RateGovernor, RateLimit};
pub use manager::{
    ChannelConfig, ChannelError, ChannelHealth, ChannelManager, ChannelPrincipal, ChannelTarget,
    RespondTo,
};

use serde::{Deserialize, Serialize};

/// The default number of messages a channel may send per minute.
pub const DEFAULT_MESSAGES_PER_MINUTE: u32 = 20;

/// The delivery receipt an adapter returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryReceipt {
    /// The provider's own message id, when there is one.
    pub message_id: Option<String>,
    /// The provider's own timestamp, when there is one.
    pub timestamp: Option<String>,
}

/// A message that arrived on a channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundMessage {
    /// The channel the message arrived on.
    pub channel: String,
    /// The chat it arrived in.
    pub chat_id: String,
    /// The thread of the chat, when the chat is a forum or a group with topics.
    pub thread_id: Option<String>,
    /// The provider's own message id.
    pub message_id: Option<String>,
    /// Who sent it, in the channel's own identity namespace.
    pub sender_id: String,
    /// The sender's display name.
    pub sender_name: Option<String>,
    /// The text of the message.
    pub text: String,
    /// The kind of media the message carried, if any.
    pub media_kind: Option<String>,
    /// A reference to the media, never the media itself.
    pub media_ref: Option<String>,
    /// Whether the bot was mentioned in the message.
    pub mentioned_bot: bool,
    /// Whether the chat is a direct message.
    pub is_direct: bool,
    /// The key that makes a redelivery idempotent.
    pub idempotency_key: Option<String>,
}

/// A message to deliver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutboundMessage {
    /// A plain text message.
    Text { text: String },
    /// A message that may contain markup.
    Markdown { text: String },
    /// A file to send.
    File {
        path: String,
        caption: Option<String>,
    },
    /// An image to send.
    Image {
        path: String,
        caption: Option<String>,
    },
    /// A voice note.
    Voice {
        path: String,
        caption: Option<String>,
    },
    /// A message with buttons.
    Actions { text: String, buttons: Vec<Button> },
}

impl OutboundMessage {
    /// The text the message carries, for the transcript.
    pub fn text(&self) -> &str {
        match self {
            OutboundMessage::Text { text }
            | OutboundMessage::Markdown { text }
            | OutboundMessage::Actions { text, .. } => text,
            OutboundMessage::File { caption, .. }
            | OutboundMessage::Image { caption, .. }
            | OutboundMessage::Voice { caption, .. } => caption.as_deref().unwrap_or_default(),
        }
    }

    /// The kind of media the message carries.
    pub fn media_kind(&self) -> Option<&'static str> {
        match self {
            OutboundMessage::Text { .. } | OutboundMessage::Markdown { .. } => None,
            OutboundMessage::Actions { .. } => None,
            OutboundMessage::File { .. } => Some("file"),
            OutboundMessage::Image { .. } => Some("image"),
            OutboundMessage::Voice { .. } => Some("voice"),
        }
    }
}

/// A button on an actionable message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    /// The text on the button.
    pub label: String,
    /// The value sent back when the button is pressed.
    pub value: String,
    /// Whether the button removes the message after it is pressed.
    pub one_time: bool,
}

#[derive(Default)]
pub struct ChannelsPlugin;

impl ChannelsPlugin {
    pub const ID: &'static str = "phoenix.channels.core";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl phoenix_plugin_sdk::PhoenixPlugin for ChannelsPlugin {
    fn manifest(&self) -> phoenix_plugin_sdk::PluginManifest {
        phoenix_plugin_sdk::PluginManifest {
            id: Self::ID.to_string(),
            name: "Phoenix Messaging Channels & Webhooks".into(),
            version: "0.1.0".into(),
            category: phoenix_plugin_sdk::PluginCategory::Integration,
            capabilities: vec![
                "channels.messaging".into(),
                "channels.discord".into(),
                "channels.slack".into(),
                "channels.telegram".into(),
            ],
            requested_permissions: vec!["network:egress"],
        }
    }

    async fn init(&self, _ctx: &phoenix_plugin_sdk::PluginContext) -> Result<(), phoenix_plugin_sdk::PluginError> {
        tracing::info!(plugin = Self::ID, "channels plugin initialized");
        Ok(())
    }

    async fn start(&self, _ctx: &phoenix_plugin_sdk::PluginContext) -> Result<(), phoenix_plugin_sdk::PluginError> {
        tracing::info!(plugin = Self::ID, "channels plugin active");
        Ok(())
    }

    async fn stop(&self, _ctx: &phoenix_plugin_sdk::PluginContext) -> Result<(), phoenix_plugin_sdk::PluginError> {
        tracing::info!(plugin = Self::ID, "channels plugin stopped");
        Ok(())
    }

    async fn health(&self) -> Result<phoenix_plugin_sdk::HealthStatus, phoenix_plugin_sdk::PluginError> {
        Ok(phoenix_plugin_sdk::HealthStatus {
            state: phoenix_plugin_sdk::LifecycleState::Running,
            healthy: true,
            message: Some("Channel adapters operational".into()),
        })
    }
}
