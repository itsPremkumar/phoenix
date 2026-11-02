//! Dedicated Multimodal Tool Plugin (`phoenix.tools.multimodal`).
//!
//! Provides computer vision, OCR, document layout analysis, and audio
//! ingestion tools as isolated plugin capabilities.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct MultimodalToolPlugin {
    manifest: PluginManifest,
}

impl MultimodalToolPlugin {
    pub const ID: &'static str = "phoenix.tools.multimodal";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "multimodal"));
        manifest.capabilities.extend([
            "multimodal.ocr".into(),
            "multimodal.vision".into(),
            "multimodal.audio".into(),
        ]);
        manifest.requested_permissions.insert("tools.register".into());
        Self { manifest }
    }
}

impl Default for MultimodalToolPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for MultimodalToolPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "multimodal tool plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "multimodal tool plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
