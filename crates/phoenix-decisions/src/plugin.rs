//! Phoenix Exact-Decision Reuse Plugin (`phoenix.decisions`).

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct DecisionsPlugin {
    manifest: PluginManifest,
}

impl Default for DecisionsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl DecisionsPlugin {
    pub const ID: &'static str = "phoenix.decisions";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("caching", "decisions"));
        manifest.capabilities.extend([
            "decisions.cache".into(),
            "decisions.fingerprint".into(),
        ]);
        manifest.requested_permissions.insert("cache.access".into());

        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for DecisionsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Decisions plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Decisions plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
