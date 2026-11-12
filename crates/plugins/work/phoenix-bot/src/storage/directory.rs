//! The bot directory: the handle on the durable bot profiles.
//!
//! The plugin host exposes one repository instance to the agent runtime
//! without introducing a second profile store or changing bot persistence
//! semantics. That handle is a bot concern, so it lives with the bot.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

/// The shared handle on the durable bot rows.
#[derive(Clone)]
pub struct BotDirectory {
    repository: Arc<dyn phoenix_storage_surrealdb::BotRepository>,
}

impl BotDirectory {
    pub fn new(repository: Arc<dyn phoenix_storage_surrealdb::BotRepository>) -> Self {
        Self { repository }
    }

    pub fn repository(&self) -> Arc<dyn phoenix_storage_surrealdb::BotRepository> {
        self.repository.clone()
    }
}

/// Lifecycle adapter exposing the selected host bot repository to the agent runtime.
pub struct BotDirectoryPlugin {
    manifest: PluginManifest,
    directory: Arc<BotDirectory>,
}

impl BotDirectoryPlugin {
    pub const ID: &'static str = "phoenix.bots.directory";
    pub const SERVICE: &'static str = "phoenix.bots.directory";

    pub fn new(directory: Arc<BotDirectory>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("bots", "directory"));
        manifest.capabilities.push("bots.directory".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            directory,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for BotDirectoryPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(Self::SERVICE, self.directory.clone())
            .map_err(|error| error.to_string())
    }
}
