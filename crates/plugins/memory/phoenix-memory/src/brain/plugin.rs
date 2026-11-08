//! Phoenix Brain & Directives Plugin (`phoenix.brain`).

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct BrainPlugin {
    manifest: PluginManifest,
}

impl Default for BrainPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl BrainPlugin {
    pub const ID: &'static str = "phoenix.brain";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("system", "brain"));
        manifest
            .capabilities
            .extend(["brain.directives".into(), "brain.load".into()]);
        manifest
            .requested_permissions
            .insert("system.directives".into());

        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for BrainPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Brain directives plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Brain directives plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
