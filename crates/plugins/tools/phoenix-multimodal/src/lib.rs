//! Phoenix Multimodal Plugin (`phoenix.multimodal`).
#![allow(unused_imports, unused_assignments, dead_code)]
//!
//! Provides computer vision, optical character recognition (OCR),
//! audio listening, and wake-word detection capabilities.

pub mod audio;
pub mod multimodal_tools;
pub mod ocr;
pub mod vision;
pub mod wake_word;
pub use multimodal_tools as multimodal;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct MultimodalPlugin {
    manifest: PluginManifest,
}

impl Default for MultimodalPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl MultimodalPlugin {
    pub const ID: &'static str = "phoenix.multimodal";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "multimodal"));
        manifest.capabilities.extend([
            "multimodal.ocr".into(),
            "multimodal.vision".into(),
            "multimodal.audio".into(),
            "multimodal.wake_word".into(),
        ]);
        manifest
            .requested_permissions
            .insert("multimodal.capture".into());
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for MultimodalPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Multimodal plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Multimodal plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
