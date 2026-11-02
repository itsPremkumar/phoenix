//! Cognitive planning, memory, and state routes.

pub mod agent_memory;
pub mod autopilot;
pub mod brain;
pub mod context_windows;
pub mod experience;
pub mod graph;
pub mod letta;
pub mod memory;
pub mod plan_mode;
pub mod proactive;

use async_trait::async_trait;
use axum::Router;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use crate::AppState;

/// Phoenix Cognitive API Plugin (`phoenix.api.cognitive`).
#[derive(Default)]
pub struct CognitiveApiPlugin;

impl CognitiveApiPlugin {
    pub const ID: &'static str = "phoenix.api.cognitive";

    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl PhoenixPlugin for CognitiveApiPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("cognitive", "memory"));
        manifest.capabilities.extend([
            "cognitive.memory".into(),
            "cognitive.brain".into(),
            "cognitive.graph".into(),
            "cognitive.letta".into(),
            "cognitive.proactive".into(),
            "cognitive.plan_mode".into(),
            "cognitive.autopilot".into(),
        ]);
        manifest.requested_permissions.insert("memory.read".into());
        manifest.requested_permissions.insert("memory.write".into());
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Cognitive API plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Cognitive API plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(plan_mode::router())
        .merge(memory::router())
        .merge(letta::router())
        .merge(context_windows::router())
        .merge(brain::router())
        .merge(graph::router())
        .merge(proactive::router())
        .merge(autopilot::router())
}
