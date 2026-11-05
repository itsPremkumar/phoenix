//! Phoenix Deep Research Plugin (`phoenix.research`).

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct ResearchPlugin {
    manifest: PluginManifest,
}

impl Default for ResearchPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ResearchPlugin {
    pub const ID: &'static str = "phoenix.research";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("intelligence", "research"));
        manifest.capabilities.extend([
            "research.deep".into(),
            "research.council".into(),
            "research.citations".into(),
        ]);
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for ResearchPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Deep Research plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Deep Research plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
