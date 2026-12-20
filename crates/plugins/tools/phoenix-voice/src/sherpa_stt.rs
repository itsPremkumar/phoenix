//! sherpa-onnx speech-to-text engines: offline transcription of an audio file
//! and streaming recognition for the realtime voice socket.
//!
//! The recognizers are constructed from resolved model files only; every
//! failure is typed and names the engine. No cloud fallback happens here.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OnlineRecognizer, OnlineRecognizerConfig,
    OnlineStream, Wave,
};

use crate::sherpa_models::SttModelFiles;
use crate::{SttConfig, Transcriber, VoiceError, MAX_AUDIO_BYTES};

/// Engine name reported to the API and the frontend.
pub const ENGINE: &str = "sherpa";

/// Convert signed 16-bit PCM to the normalised `f32` samples sherpa consumes.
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

fn apply_model_files(
    model: &mut sherpa_onnx::OfflineModelConfig,
    files: &SttModelFiles,
    threads: i32,
) {
    model.transducer.encoder = Some(files.encoder.display().to_string());
    model.transducer.decoder = Some(files.decoder.display().to_string());
    model.transducer.joiner = Some(files.joiner.display().to_string());
    model.tokens = Some(files.tokens.display().to_string());
    model.num_threads = threads;
}

/// Offline recognizer behind the [`Transcriber`] trait.
pub struct SherpaTranscriber {
    recognizer: OfflineRecognizer,
}

impl SherpaTranscriber {
    /// Build the offline recognizer from resolved model files.
    pub fn new(files: &SttModelFiles, threads: i32) -> Result<Self, VoiceError> {
        let mut config = OfflineRecognizerConfig::default();
        apply_model_files(&mut config.model_config, files, threads);
        let recognizer = OfflineRecognizer::create(&config).ok_or_else(|| {
            VoiceError::EngineInit {
                engine: ENGINE.into(),
                reason: "sherpa-onnx refused the offline recognizer configuration".into(),
            }
        })?;
        Ok(Self { recognizer })
    }
}

#[async_trait]
impl Transcriber for SherpaTranscriber {
    fn name(&self) -> &'static str {
        ENGINE
    }

    async fn transcribe(
        &self,
        audio: &PathBuf,
        config: &SttConfig,
    ) -> Result<String, VoiceError> {
        // Fail closed: an empty model must never reach the native engine.
        ensure_stt_request(config)?;
        let metadata = tokio::fs::metadata(audio)
            .await
            .map_err(|error| VoiceError::Io(error.to_string()))?;
        if metadata.len() > MAX_AUDIO_BYTES as u64 {
            return Err(VoiceError::TooLarge);
        }
        let wave = Wave::read(&audio.display().to_string()).ok_or_else(|| {
            VoiceError::AudioInvalid {
                reason: format!("could not decode {}", audio.display()),
            }
        })?;
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(wave.sample_rate(), wave.samples());
        self.recognizer.decode(&stream);
        stream
            .get_result()
            .map(|result| result.text.trim().to_string())
            .ok_or_else(|| VoiceError::Engine {
                engine: ENGINE.into(),
                reason: "the offline recognizer returned no result".into(),
            })
    }
}

/// Shared streaming recognizer: one model, one stream per voice session.
pub struct SherpaStreamingRecognizer {
    recognizer: Arc<OnlineRecognizer>,
}

impl SherpaStreamingRecognizer {
    /// Build the streaming recognizer from resolved model files.
    pub fn new(files: &SttModelFiles, threads: i32) -> Result<Self, VoiceError> {
        let mut config = OnlineRecognizerConfig::default();
        config.model_config.transducer.encoder = Some(files.encoder.display().to_string());
        config.model_config.transducer.decoder = Some(files.decoder.display().to_string());
        config.model_config.transducer.joiner = Some(files.joiner.display().to_string());
        config.model_config.tokens = Some(files.tokens.display().to_string());
        config.model_config.num_threads = threads;
        config.enable_endpoint = true;
        config.decoding_method = Some("greedy_search".into());
        let recognizer = OnlineRecognizer::create(&config).ok_or_else(|| {
            VoiceError::EngineInit {
                engine: ENGINE.into(),
                reason: "sherpa-onnx refused the streaming recognizer configuration".into(),
            }
        })?;
        Ok(Self {
            recognizer: Arc::new(recognizer),
        })
    }

    /// One stream for one voice session.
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
    pub fn endpoint_take_final(&self) -> Option<String> {
        if !self.recognizer.is_endpoint(&self.stream) {
            return None;
        }
        let text = self.partial();
        self.recognizer.reset(&self.stream);
        Some(text)
    }
}
