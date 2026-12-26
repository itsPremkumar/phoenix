#![forbid(unsafe_code)]
pub mod adapters;
pub mod bindings;
pub mod discord_slack;
pub mod governor;
pub mod manager;
pub mod relay;
pub mod router;
pub mod routes;
pub mod telegram;

pub use bindings::{BindingError, BotBindings, BotChannelBinding};
pub use governor::{RateGovernor, RateLimit};
pub use manager::{
    ChannelConfig, ChannelError, ChannelHealth, ChannelManager, ChannelPrincipal, ChannelTarget,
    RespondTo,
};

use serde::{Deserialize, Serialize};

pub const DEFAULT_MESSAGES_PER_MINUTE: u32 = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryReceipt {
    pub message_id: Option<String>,
    pub timestamp: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundMessage {
    pub channel: String,
    pub chat_id: String,
    pub thread_id: Option<String>,
    pub message_id: Option<String>,
    pub sender_id: String,
    pub sender_name: Option<String>,
    pub text: String,
    pub media_kind: Option<String>,
    pub media_ref: Option<String>,
    pub mentioned_bot: bool,
    pub is_direct: bool,
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutboundMessage {
    Text {
        text: String,
    },
    Markdown {
        text: String,
    },
    File {
        path: String,
        caption: Option<String>,
    },
    Image {
        path: String,
        caption: Option<String>,
    },
    Voice {
        path: String,
        caption: Option<String>,
    },
    Actions {
        text: String,
        buttons: Vec<Button>,
    },
}

impl OutboundMessage {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    pub label: String,
    pub value: String,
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
impl phoenix_plugins::PhoenixPlugin for ChannelsPlugin {
    fn manifest(&self) -> phoenix_plugins::PluginManifest {
        let mut manifest =
            phoenix_plugins::PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(phoenix_plugins::PluginCategory::new(
            "integration",
            "channels",
        ));
        manifest.capabilities.extend([
            "channels.messaging".into(),
            "channels.discord".into(),
            "channels.slack".into(),
            "channels.telegram".into(),
        ]);
        manifest
            .requested_permissions
            .insert("integration.channels".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        manifest
    }

    async fn activate(&self, context: phoenix_plugins::PluginContext) -> Result<(), String> {
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::router::create_router(),
            )
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "channels plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "channels plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
pub(crate) fn futures_block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(future)
}
