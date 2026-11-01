//! Continuity Plugin Lifecycle Registration.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct ContinuityPlugin {
    enabled: bool,
}

impl Default for ContinuityPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ContinuityPlugin {
    pub const ID: &'static str = "phoenix.continuity.core";

    pub fn new() -> Self {
        Self { enabled: true }
    }
}

#[async_trait]
impl PhoenixPlugin for ContinuityPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("continuity", "context"));
        manifest.capabilities.extend([
            "continuity.identity.resolve".into(),
            "continuity.context.assemble".into(),
            "continuity.session.handoff".into(),
            "continuity.connector.sync".into(),
        ]);
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!("Activated Phoenix Continuity Plugin ({})", Self::ID);
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
