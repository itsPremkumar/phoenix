//! Phoenix Agent Eye Plugin (`phoenix.agent_eye`).
//!
//! Provides perceptual tracing, real-time agent observation, and multi-modal
//! execution monitoring as an independent plugin crate.

pub mod agent_eye;
pub use agent_eye::*;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct AgentEyePlugin {
    manifest: PluginManifest,
}

impl AgentEyePlugin {
    pub const ID: &'static str = "phoenix.agent_eye";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "observation"));
        manifest.capabilities.extend([
            "agent_eye.observe".into(),
            "agent_eye.perceive".into(),
            "agent_eye.trace".into(),
        ]);
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

impl Default for AgentEyePlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for AgentEyePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Agent Eye observer plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Agent Eye observer plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
