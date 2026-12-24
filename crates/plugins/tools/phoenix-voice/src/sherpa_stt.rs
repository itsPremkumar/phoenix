//! sherpa-onnx speech-to-text engines: offline transcription of an audio file
//! and streaming recognition for the realtime voice socket.
//!
//! The recognizers are constructed from resolved model files only; every
//! failure is typed and names the engine. No cloud fallback happens here.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use sherpa_onnx::{OnlineRecognizer, OnlineRecognizerConfig, OnlineStream, Wave};

use crate::sherpa_models::SttModelFiles;
use crate::{SttConfig, Transcriber, VoiceError, MAX_AUDIO_BYTES};

/// Engine name reported to the API and the frontend.
pub const ENGINE: &str = "sherpa";

/// Convert signed 16-bit PCM to the normalised `f32` samples sherpa consumes.
#[must_use]
pub fn pcm16_to_f32(samples: &[i16]) -> Vec<f32> {
    samples
        .iter()
        .map(|&sample| f32::from(sample) / 32768.0)
        .collect()
}

/// Fail-closed request guard, checked before the native engine is touched.
pub(crate) fn ensure_stt_request(config: &SttConfig) -> Result<(), VoiceError> {
    if config.model.trim().is_empty() {
        return Err(VoiceError::MissingModel {
            engine: config.engine.as_str().into(),
        });
    }
    Ok(())
}

/// The streaming Zipformer model is the one Phoenix installs, so both the file
/// and the socket path drive an `OnlineRecognizer`; feeding a whole file is
/// just a stream with `input_finished()` at the end.
fn online_config(files: &SttModelFiles, threads: i32) -> OnlineRecognizerConfig {
    let mut config = OnlineRecognizerConfig::default();
    config.model_config.transducer.encoder = Some(files.encoder.display().to_string());
    config.model_config.transducer.decoder = Some(files.decoder.display().to_string());
    config.model_config.transducer.joiner = Some(files.joiner.display().to_string());
    config.model_config.tokens = Some(files.tokens.display().to_string());
    config.model_config.num_threads = threads;
    config.enable_endpoint = true;
    config.decoding_method = Some("greedy_search".into());
    config
}

/// File-in/text-out recognizer behind the [`Transcriber`] trait.
pub struct SherpaTranscriber {
    recognizer: OnlineRecognizer,
}

impl std::fmt::Debug for SherpaTranscriber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SherpaTranscriber").finish_non_exhaustive()
    }
}

impl SherpaTranscriber {
    /// Build the recognizer from resolved model files.
    ///
    /// # Errors
    ///
    /// Returns [`VoiceError::EngineInit`] when sherpa-onnx refuses the
    /// recognizer configuration.
    pub fn new(files: &SttModelFiles, threads: i32) -> Result<Self, VoiceError> {
        let config = online_config(files, threads);
        let recognizer =
            OnlineRecognizer::create(&config).ok_or_else(|| VoiceError::EngineInit {
                engine: ENGINE.into(),
                reason: "sherpa-onnx refused the recognizer configuration".into(),
            })?;
        Ok(Self { recognizer })
    }
}

#[async_trait]
impl Transcriber for SherpaTranscriber {
    fn name(&self) -> &'static str {
        ENGINE
    }

    async fn transcribe(&self, audio: &Path, config: &SttConfig) -> Result<String, VoiceError> {
        // Fail closed: an empty model must never reach the native engine.
        ensure_stt_request(config)?;
        let metadata = tokio::fs::metadata(audio)
            .await
            .map_err(|error| VoiceError::Io(error.to_string()))?;
        if usize::try_from(metadata.len()).map_or(true, |len| len > MAX_AUDIO_BYTES) {
            return Err(VoiceError::TooLarge);
        }
        let wave =
            Wave::read(&audio.display().to_string()).ok_or_else(|| VoiceError::AudioInvalid {
                reason: format!("could not decode {}", audio.display()),
            })?;
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(wave.sample_rate(), wave.samples());
        stream.input_finished();
        while self.recognizer.is_ready(&stream) {
            self.recognizer.decode(&stream);
        }
        self.recognizer
            .get_result(&stream)
            .map(|result| result.text.trim().to_string())
            .ok_or_else(|| VoiceError::Engine {
                engine: ENGINE.into(),
                reason: "the recognizer returned no result for the audio".into(),
            })
    }
}

/// Shared streaming recognizer: one model, one stream per voice session.
pub struct SherpaStreamingRecognizer {
    recognizer: Arc<OnlineRecognizer>,
}

impl std::fmt::Debug for SherpaStreamingRecognizer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SherpaStreamingRecognizer")
            .finish_non_exhaustive()
    }
}

impl SherpaStreamingRecognizer {
    /// Build the streaming recognizer from resolved model files.
    ///
    /// # Errors
    ///
    /// Returns [`VoiceError::EngineInit`] when sherpa-onnx refuses the
    /// recognizer configuration.
    pub fn new(files: &SttModelFiles, threads: i32) -> Result<Self, VoiceError> {
        let config = online_config(files, threads);
        let recognizer =
            OnlineRecognizer::create(&config).ok_or_else(|| VoiceError::EngineInit {
                engine: ENGINE.into(),
                reason: "sherpa-onnx refused the streaming recognizer configuration".into(),
            })?;
        Ok(Self {
            recognizer: Arc::new(recognizer),
        })
    }

    /// One stream for one voice session.
    #[must_use]
    pub fn stream(&self) -> SherpaStream {
        SherpaStream {
            stream: self.recognizer.create_stream(),
            recognizer: Arc::clone(&self.recognizer),
        }
    }
}

/// Per-session streaming state. The recognizer is shared; the stream is not.
pub struct SherpaStream {
    recognizer: Arc<OnlineRecognizer>,
    stream: OnlineStream,
}

impl std::fmt::Debug for SherpaStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SherpaStream").finish_non_exhaustive()
    }
}

impl SherpaStream {
    /// Feed mono PCM16 at the given rate.
    pub fn accept_pcm16(&self, sample_rate: i32, samples: &[i16]) {
        self.stream
            .accept_waveform(sample_rate, &pcm16_to_f32(samples));
    }

    /// Signal that no more audio will arrive for this utterance.
    pub fn input_finished(&self) {
        self.stream.input_finished();
    }

    /// Decode everything ready and return the current hypothesis.
    #[must_use]
    pub fn partial(&self) -> String {
        while self.recognizer.is_ready(&self.stream) {
            self.recognizer.decode(&self.stream);
        }
        self.recognizer
            .get_result(&self.stream)
            .map(|result| result.text.trim().to_string())
            .unwrap_or_default()
    }

    /// Return the final text once endpointing fires, then reset for the next turn.
    #[must_use]
    pub fn endpoint_take_final(&self) -> Option<String> {
        if !self.recognizer.is_endpoint(&self.stream) {
            return None;
        }
        let text = self.partial();
        self.recognizer.reset(&self.stream);
        Some(text)
    }
}
