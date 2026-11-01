//! Phoenix Fleet & Subagent Orchestration Plugin (`phoenix.fleet.core`).

pub mod batches;
pub mod router;
pub mod supervision;

use async_trait::async_trait;
use phoenix_plugin_sdk::{
    HealthStatus, LifecycleState, PhoenixPlugin, PluginCategory, PluginContext, PluginError,
    PluginManifest,
};

pub use batches::{SubagentBatch, SubagentBatchTask};
pub use router::create_router;
pub use supervision::{RestartStrategy, SupervisorNode};

#[derive(Default)]
pub struct FleetPlugin;

impl FleetPlugin {
    pub const ID: &'static str = "phoenix.fleet.core";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for FleetPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID.to_string(),
            name: "Phoenix Fleet & Subagent Orchestrator".into(),
            version: "0.1.0".into(),
            category: PluginCategory::Agents,
            capabilities: vec![
                "fleet.fan_out".into(),
                "fleet.barrier".into(),
                "fleet.supervision".into(),
            ],
            requested_permissions: vec!["agents:fleet"],
        }
    }

    async fn init(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "fleet plugin initialized");
        Ok(())
    }

    async fn start(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "fleet plugin active");
        Ok(())
    }

    async fn stop(&self, _ctx: &PluginContext) -> Result<(), PluginError> {
        tracing::info!(plugin = Self::ID, "fleet plugin stopped");
        Ok(())
    }

    async fn health(&self) -> Result<HealthStatus, PluginError> {
        Ok(HealthStatus {
            state: LifecycleState::Running,
            healthy: true,
            message: Some("Fleet supervisor operational".into()),
        })
    }
}
