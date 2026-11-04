//! Collaboration (A2A / ACP) Plugin implementation.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct CollaborationPlugin {
    manifest: PluginManifest,
}

impl Default for CollaborationPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl CollaborationPlugin {
    pub const ID: &'static str = "phoenix.collaboration.core";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("collaboration", "agent_mesh"));
        manifest.capabilities.extend([
            "collaboration.a2a".into(),
            "collaboration.acp".into(),
            "collaboration.agent_card".into(),
        ]);
        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for CollaborationPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        Ok(())
    }
}
