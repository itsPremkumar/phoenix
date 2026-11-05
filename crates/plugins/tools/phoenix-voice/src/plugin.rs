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
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for VoicePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_route(
                "/api/plugins/phoenix.voice.core/v1",
                crate::router::create_router(),
            )
            .map_err(|error| error.to_string())
    }
}
