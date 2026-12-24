//! sherpa-onnx text-to-speech: one offline engine that writes a WAV file.
//!
//! The engine is built from resolved model files; a Kokoro-style model is
//! selected when a voices file resolved, a VITS model otherwise. Empty text or
//! an empty voice is refused before the native engine is called.

use std::path::Path;

use async_trait::async_trait;
use sherpa_onnx::{
    GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsKokoroModelConfig,
    OfflineTtsModelConfig, OfflineTtsVitsModelConfig,
};

use crate::sherpa_models::TtsModelFiles;
use crate::{Synthesizer, TtsConfig, VoiceError, MAX_SPEECH_CHARS};

/// Engine name reported to the API and the frontend.
pub const ENGINE: &str = "sherpa";

/// Fail-closed request guard: text, length, voice and numeric speaker id are
/// all validated before the native engine is called. Returns the speaker id.
pub(crate) fn ensure_tts_request(text: &str, config: &TtsConfig) -> Result<i32, VoiceError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(VoiceError::EmptyText);
    }
    if trimmed.chars().count() > MAX_SPEECH_CHARS {
        return Err(VoiceError::TextTooLong);
    }
    let voice = config.voice.trim();
    if voice.is_empty() {
        return Err(VoiceError::MissingVoice {
            engine: config.engine.as_str().into(),
        });
    }
    voice.parse().map_err(|_| VoiceError::Engine {
        engine: ENGINE.into(),
        reason: format!("the sherpa voice must be a numeric speaker id, got {voice:?}"),
    })
}

/// Offline TTS engine behind the [`Synthesizer`] trait.
pub struct SherpaSynthesizer {
    tts: OfflineTts,
}

impl std::fmt::Debug for SherpaSynthesizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SherpaSynthesizer").finish_non_exhaustive()
    }
}

impl SherpaSynthesizer {
    /// Build the TTS engine from resolved model files.
    ///
    /// # Errors
    ///
    /// Returns [`VoiceError::EngineInit`] when sherpa-onnx refuses the TTS
    /// configuration.
    pub fn new(files: &TtsModelFiles, threads: i32) -> Result<Self, VoiceError> {
        let mut model = OfflineTtsModelConfig {
            num_threads: threads,
            ..OfflineTtsModelConfig::default()
        };
        let data_dir = files.data_dir.as_ref().map(|dir| dir.display().to_string());
        let lexicon = files
            .lexicon
            .as_ref()
            .map(|file| file.display().to_string());
        match &files.voices {
            Some(voices) => {
                model.kokoro = OfflineTtsKokoroModelConfig {
                    model: Some(files.model.display().to_string()),
                    voices: Some(voices.display().to_string()),
                    tokens: Some(files.tokens.display().to_string()),
                    lexicon,
                    data_dir,
                    ..OfflineTtsKokoroModelConfig::default()
                };
            }
            None => {
                model.vits = OfflineTtsVitsModelConfig {
                    model: Some(files.model.display().to_string()),
                    tokens: Some(files.tokens.display().to_string()),
                    data_dir,
                    ..OfflineTtsVitsModelConfig::default()
                };
            }
        }
        let config = OfflineTtsConfig {
            model,
            ..OfflineTtsConfig::default()
        };
        let tts = OfflineTts::create(&config).ok_or_else(|| VoiceError::EngineInit {
            engine: ENGINE.into(),
            reason: "sherpa-onnx refused the TTS configuration".into(),
        })?;
        Ok(Self { tts })
    }
}

#[async_trait]
impl Synthesizer for SherpaSynthesizer {
    fn name(&self) -> &'static str {
        ENGINE
    }

    async fn synthesize(
        &self,
        text: &str,
        output: &Path,
        config: &TtsConfig,
    ) -> Result<(), VoiceError> {
        let speaker_id = ensure_tts_request(text, config)?;
        let generation = GenerationConfig {
            sid: speaker_id,
            ..GenerationConfig::default()
        };
        // A fn pointer keeps the generic callback parameter inferable.
        let no_callback: Option<fn(&[f32], f32) -> bool> = None;
        let audio = self
            .tts
            .generate_with_config(text.trim(), &generation, no_callback)
            .ok_or_else(|| VoiceError::Engine {
                engine: ENGINE.into(),
                reason: "the TTS engine produced no audio".into(),
            })?;
        let written = sherpa_onnx::write(
            &output.display().to_string(),
            audio.samples(),
            audio.sample_rate(),
        );
        if !written {
            return Err(VoiceError::Io(format!(
                "could not write {}",
                output.display()
            )));
        }
        Ok(())
    }
}
