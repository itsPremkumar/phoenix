//! Phoenix Group Chat Plugin (`phoenix.groupchat`).
//!
//! Exposes multi-agent round-table conversations, thread rooms, and peer messaging
//! as an independent, modular plugin crate.

pub mod group_chat;
pub use group_chat::*;

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_storage_surrealdb::GroupGraphRepository;

// The group's messages are the messages plugin's messages. This crate used to
// carry a second `ChatMessage` — a different shape, with a timestamp in
// milliseconds — that nothing ever constructed. The group chat writes through
// the storage layer's group repository, and the messages plugin owns the
// conversation vocabulary.

pub struct GroupChatPlugin {
    manifest: PluginManifest,
    groups: Option<Arc<dyn GroupGraphRepository>>,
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

        Self {
            manifest,
            groups: None,
        }
    }

    /// The durable group repository the rooms and their messages live in.
    pub fn with_repository(mut self, groups: Arc<dyn GroupGraphRepository>) -> Self {
        self.groups = Some(groups);
        self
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

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // The plugin owns its surface: the group chat tool is registered here,
        // under this plugin's own id. A host that registers the same tool
        // under a different id is a second owner of one capability.
        let groups = self
            .groups
            .clone()
            .ok_or_else(|| "the group chat plugin needs the group repository".to_owned())?;
        context
            .register_tool(Arc::new(GroupChatTool::new(Some(groups))))
            .map_err(|error| error.to_string())?;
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
