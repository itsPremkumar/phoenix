//! Phoenix Workforce Plugin (`phoenix.workforce.core`).
//!
//! Provides agent workforce rosters, specialist councils, and emergency war rooms.

pub mod roster;
pub mod router;
pub mod war_room;

use async_trait::async_trait;
use phoenix_plugin_sdk::{
    HealthStatus, LifecycleState, PhoenixPlugin, PluginCategory, PluginContext, PluginError,
    PluginManifest,
};
use std::sync::Arc;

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
        PluginManifest {
            id: Self::ID.to_string(),
            name: "Phoenix Workforce Coordinator".into(),
            version: "0.1.0".into(),
            category: PluginCategory::Agents,
            capabilities: vec![
                "workforce.roster".into(),
                "workforce.war_room".into(),
                "workforce.councils".into(),
            ],
            requested_permissions: vec!["agents:workforce"],
        }
    }

    async fn init(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "workforce plugin initialized");
        Ok(())
    }

    async fn start(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "workforce plugin active");
        Ok(())
    }

    async fn stop(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "workforce plugin stopped");
        Ok(())
    }

    async fn health(&self) -> Result<HealthStatus, PluginError> {
        Ok(HealthStatus {
            state: LifecycleState::Running,
            healthy: true,
            message: Some(format!("{} active workers", self.roster.list().len())),
        })
    }
}
