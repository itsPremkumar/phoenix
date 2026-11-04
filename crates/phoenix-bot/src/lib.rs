//! Phoenix Bot Plugin (`phoenix.bot.core`).
//!
//! Provides specialist bot profiles, capabilities resolution, fleet health,
//! autonomous routines, and agent-to-agent inbox management.

pub mod api;
pub mod domain;
pub mod forge;
pub mod presets;
pub mod services;
pub mod storage;
pub mod superagent;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use std::sync::Arc;

pub use api::create_bot_router;
pub use domain::*;
pub use forge::*;
pub use presets::*;
pub use services::BotService;
pub use storage::{BotRepository, SurrealBotStore};

pub struct PhoenixBotPlugin {
    service: Arc<BotService>,
}

impl PhoenixBotPlugin {
    pub const ID: &'static str = "phoenix.bot.core";

    pub fn new(service: Arc<BotService>) -> Self {
        Self { service }
    }

    pub fn service(&self) -> Arc<BotService> {
        self.service.clone()
    }
}

#[async_trait]
impl PhoenixPlugin for PhoenixBotPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("agents", "bot"));
        manifest.capabilities.extend([
            "bot.profile".into(),
            "bot.capabilities".into(),
            "bot.performance".into(),
            "bot.inbox".into(),
            "bot.routines".into(),
            "bot.health".into(),
            "bot.kill_switch".into(),
            "bot.audit".into(),
        ]);
        manifest.requested_permissions.insert("agents.bot".into());
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "phoenix bot plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "phoenix bot plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
