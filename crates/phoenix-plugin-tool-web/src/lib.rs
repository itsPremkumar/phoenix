//! Dedicated Web & Search Tool Plugin (`phoenix.tools.web`).
//!
//! Exposes internet search, content fetching, URL validation, and DOM extraction
//! following the Cordis plugin contract.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct WebToolPlugin {
    manifest: PluginManifest,
}

impl WebToolPlugin {
    pub const ID: &'static str = "phoenix.tools.web";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "web"));
        manifest.capabilities.extend([
            "web.search".into(),
            "web.fetch".into(),
            "web.extract".into(),
        ]);
        manifest.requested_permissions.insert("network.http".into());
        manifest.requested_permissions.insert("tools.register".into());
        Self { manifest }
    }
}

impl Default for WebToolPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for WebToolPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "web tool plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "web tool plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
