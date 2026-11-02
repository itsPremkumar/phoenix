//! Phoenix Workforce Plugin (`phoenix.workforce.core`).
#![allow(unused_imports, dead_code)]
//!
//! Provides agent workforce rosters, specialist councils, and emergency war rooms.

pub mod bots;
pub mod councils;
pub mod roster;
pub mod router;
pub mod war_room;

pub use phoenix_bot as bot_plugin;
pub use phoenix_bot::{BotProfile as FullBotProfile, BotService, PhoenixBotPlugin};

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use std::sync::Arc;

pub use bots::{BotProfile, KillSwitchState};
pub use councils::{CouncilCase, CouncilRegistry};
pub use roster::{WorkerSpec, WorkforceRoster};
pub use router::{create_router, WorkforceApiState};
pub use war_room::WarRoomSession;

pub struct WorkforcePlugin {
    roster: Arc<WorkforceRoster>,
}

impl Default for WorkforcePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkforcePlugin {
    pub const ID: &'static str = "phoenix.workforce.core";

    pub fn new() -> Self {
        Self {
            roster: Arc::new(WorkforceRoster::new()),
        }
    }

    pub fn roster(&self) -> Arc<WorkforceRoster> {
        self.roster.clone()
    }
}

#[async_trait]
impl PhoenixPlugin for WorkforcePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("agents", "workforce"));
        manifest.capabilities.extend([
            "workforce.roster".into(),
            "workforce.war_room".into(),
            "workforce.councils".into(),
        ]);
        manifest.requested_permissions.insert("agents.workforce".into());
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "workforce plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "workforce plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
