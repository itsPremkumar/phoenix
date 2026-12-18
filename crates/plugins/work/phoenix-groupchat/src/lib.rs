#![forbid(unsafe_code)]
pub mod bot_turns;
pub mod event_ingress;
pub mod group_chat;
pub mod live_events;
pub mod project_context;
pub use bot_turns::*;
pub use event_ingress::*;
pub use group_chat::*;
pub use project_context::*;

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_storage_surrealdb::GroupGraphRepository;

pub struct GroupChatPlugin {
    manifest: PluginManifest,
    groups: Option<Arc<dyn GroupGraphRepository>>,
}

impl GroupChatPlugin {
    pub const ID: &'static str = "phoenix.groupchat";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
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
