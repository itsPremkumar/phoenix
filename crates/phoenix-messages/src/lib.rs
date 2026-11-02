//! Phoenix Messages Plugin (`phoenix.messages.core`).
//!
//! Enterprise Multi-Agent Messaging, Real-time Group Chat, Direct Threads, and Reactive Activity Feeds Plugin.

pub mod api;
pub mod domain;
pub mod services;
pub mod storage;

pub use api::create_messages_router;
pub use domain::*;
pub use services::*;
pub use storage::*;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct MessagesPlugin {
    manifest: PluginManifest,
}

impl MessagesPlugin {
    pub const ID: &'static str = "phoenix.messages.core";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("communication", "messaging"));
        manifest.capabilities.extend([
            "messages.groups".into(),
            "messages.direct".into(),
            "messages.reactions".into(),
            "messages.pinning".into(),
            "messages.presence".into(),
            "messages.typing".into(),
            "messages.activity".into(),
        ]);
        manifest.requested_permissions.insert("messages.write".into());
        manifest.requested_permissions.insert("messages.read".into());

        Self { manifest }
    }
}

impl Default for MessagesPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for MessagesPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Messages plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Messages plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
