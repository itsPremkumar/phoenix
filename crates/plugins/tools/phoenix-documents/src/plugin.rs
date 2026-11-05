//! Phoenix Documents Plugin (`phoenix.documents`).

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct DocumentsPlugin {
    manifest: PluginManifest,
}

impl Default for DocumentsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl DocumentsPlugin {
    pub const ID: &'static str = "phoenix.documents";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "documents"));
        manifest
            .capabilities
            .extend(["documents.parse".into(), "documents.generate".into()]);
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for DocumentsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Documents plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Documents plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
