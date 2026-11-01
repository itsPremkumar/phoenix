//! Voice Plugin implementation.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct VoicePlugin {
    manifest: PluginManifest,
}

impl Default for VoicePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl VoicePlugin {
    pub const ID: &'static str = "phoenix.voice.core";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("voice", "multimodal"));
        manifest.capabilities.extend([
            "voice.transcription".into(),
            "voice.synthesis".into(),
            "voice.fallback_chain".into(),
        ]);
        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for VoicePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        Ok(())
    }
}
