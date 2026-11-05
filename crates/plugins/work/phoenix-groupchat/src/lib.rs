//! Phoenix Group Chat Plugin (`phoenix.groupchat`).
//!
//! Exposes multi-agent round-table conversations, thread rooms, and peer messaging
//! as an independent, modular plugin crate.

pub mod group_chat;
pub use group_chat::*;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub sender: String,
    pub recipient: Option<String>,
    pub content: String,
    pub timestamp_ms: u64,
}

pub struct GroupChatPlugin {
    manifest: PluginManifest,
}

impl GroupChatPlugin {
    pub const ID: &'static str = "phoenix.groupchat";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("collaboration", "chat"));
        manifest.capabilities.extend([
            "chat.group.send".into(),
            "chat.group.read".into(),
            "chat.group.rooms".into(),
        ]);
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

impl Default for GroupChatPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for GroupChatPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Group chat plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Group chat plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
