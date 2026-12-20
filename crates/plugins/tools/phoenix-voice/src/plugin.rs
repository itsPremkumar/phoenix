use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::router::{create_router_with, VoiceApiState};
use crate::LocalSpeech;

pub struct VoicePlugin {
    manifest: PluginManifest,
    speech: Option<LocalSpeech>,
}

impl Default for VoicePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl VoicePlugin {
    pub const ID: &'static str = "phoenix.voice.core";

    /// Plugin with no local engine; its speech routes answer 501 honestly.
    pub fn new() -> Self {
        Self::with_speech(None)
    }

    /// Plugin bound to locally hosted speech engines.
    pub fn with_speech(speech: Option<LocalSpeech>) -> Self {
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
        Self { manifest, speech }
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
                create_router_with(VoiceApiState {
                    speech: self.speech.clone(),
                }),
            )
            .map_err(|error| error.to_string())
    }
}
