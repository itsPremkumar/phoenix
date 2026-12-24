//! Silero VAD through sherpa-onnx: speech segment detection for the realtime
//! voice socket. Energy endpointing stays as the fallback when no VAD model is
//! configured.

use std::path::Path;

use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

use crate::sherpa_stt::pcm16_to_f32;
use crate::VoiceError;

/// Engine name reported to the API.
pub const ENGINE: &str = "sherpa_vad";

/// Seconds of audio kept by the detector's internal buffer.
const BUFFER_SIZE_IN_SECONDS: f32 = 30.0;

/// One detector per voice session; segments are drained in order.
pub struct SherpaVad {
    vad: VoiceActivityDetector,
}

impl std::fmt::Debug for SherpaVad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SherpaVad").finish_non_exhaustive()
    }
}

impl SherpaVad {
    /// Build the detector from the resolved Silero model path at the voice
    /// socket's sample rate (Silero expects a supported rate, e.g. 16 kHz).
    ///
    /// # Errors
    ///
    /// Returns an error when the model file is missing or sherpa-onnx refuses
    /// the detector configuration.
    pub fn new(
        model: &Path,
        sample_rate: i32,
        threshold: f32,
        min_silence_s: f32,
    ) -> Result<Self, VoiceError> {
        if !model.is_file() {
            return Err(VoiceError::ModelMissing {
                path: model.display().to_string(),
            });
        }
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(model.display().to_string()),
                threshold,
                min_silence_duration: min_silence_s,
                ..SileroVadModelConfig::default()
            },
            sample_rate,
            ..VadModelConfig::default()
        };
        let vad =
            VoiceActivityDetector::create(&config, BUFFER_SIZE_IN_SECONDS).ok_or_else(|| {
                VoiceError::EngineInit {
                    engine: ENGINE.into(),
                    reason: "sherpa-onnx refused the VAD configuration".into(),
                }
            })?;
        Ok(Self { vad })
    }

    /// Feed mono PCM16. The detector emits completed segments internally.
    pub fn push_pcm16(&self, samples: &[i16]) {
        self.vad.accept_waveform(&pcm16_to_f32(samples));
    }

    /// Drain the next completed speech segment, if any.
    #[must_use]
    pub fn take_segment(&self) -> Option<Vec<f32>> {
        let segment = self.vad.front()?;
        let samples = segment.samples().to_vec();
        self.vad.pop();
        Some(samples)
    }

    /// Flush the trailing speech after the last frame.
    pub fn flush(&self) {
        self.vad.flush();
    }
}
