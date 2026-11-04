//! Phoenix Fleet & Subagent Orchestration Plugin (`phoenix.fleet.core`).
#![allow(unused_imports, dead_code)]

pub mod batches;
pub mod router;
pub mod supervision;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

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
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("agents", "fleet"));
        manifest.capabilities.extend([
            "fleet.fan_out".into(),
            "fleet.barrier".into(),
            "fleet.supervision".into(),
        ]);
        manifest.requested_permissions.insert("agents.fleet".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // The fleet supervision HTTP surface is plugin-owned and required; a host that cannot
        // mount it fails this activation instead of hiding the surface.
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::create_router(),
            )
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "fleet plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "fleet plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
