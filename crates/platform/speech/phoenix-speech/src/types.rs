//! Core speech/voice types shared by providers and hosts.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// Host-level voice configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    pub enabled: bool,
    pub tts_provider: Option<String>,
    pub stt_provider: Option<String>,
    pub wake_word: Option<String>,
    pub voice: Option<String>,
}

/// A text-to-speech request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TtsRequest {
    pub text: String,
    pub voice: Option<String>,
    /// Provider-specific options, such as an `output` path for command providers.
    pub provider_options: serde_json::Value,
}

/// Synthesized audio returned by a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioClip {
    pub bytes: Vec<u8>,
    pub mime: String,
}

/// A speech-to-text request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SttRequest {
    pub audio: Vec<u8>,
    pub mime: String,
    pub language: Option<String>,
}

/// A transcription with optional timed segments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcript {
    pub text: String,
    pub segments: Vec<TranscriptSegment>,
}

/// One timed span of a transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// Errors produced by speech providers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpeechError {
    #[error("speech operation is not supported")]
    Unsupported,
    #[error("speech provider error: {0}")]
    Provider(String),
    #[error("invalid speech request: {0}")]
    InvalidRequest(String),
}

/// A TTS/STT provider that can be registered with [`crate::SpeechRegistry`].
#[async_trait]
pub trait SpeechProvider: Send + Sync {
    /// Stable identifier used as the registry key.
    fn id(&self) -> &'static str;
    fn supports_tts(&self) -> bool;
    fn supports_stt(&self) -> bool;
    async fn synthesize(&self, request: TtsRequest) -> Result<AudioClip, SpeechError>;
    async fn transcribe(&self, request: SttRequest) -> Result<Transcript, SpeechError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_config_default_is_disabled_and_empty() {
        let config = VoiceConfig::default();
        assert!(!config.enabled);
        assert_eq!(config.tts_provider, None);
        assert_eq!(config.stt_provider, None);
        assert_eq!(config.wake_word, None);
        assert_eq!(config.voice, None);
    }

    #[test]
    fn voice_config_serde_roundtrip() {
        let config = VoiceConfig {
            enabled: true,
            tts_provider: Some("edge".into()),
            stt_provider: Some("whisper".into()),
            wake_word: Some("hey phoenix".into()),
            voice: Some("en-US-Aria".into()),
        };
        let json = serde_json::to_string(&config).unwrap();
        let back: VoiceConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back, config);
    }

    #[test]
    fn voice_config_deserializes_partial_input() {
        let config: VoiceConfig = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(config.enabled);
        assert_eq!(config.tts_provider, None);
        assert_eq!(config.wake_word, None);
    }

    #[test]
    fn tts_request_serde_roundtrip() {
        let request = TtsRequest {
            text: "hello".into(),
            voice: Some("en-US-Aria".into()),
            provider_options: serde_json::json!({"output": "out.mp3"}),
        };
        let json = serde_json::to_string(&request).unwrap();
        let back: TtsRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back, request);
    }

    #[test]
    fn transcript_serde_roundtrip() {
        let transcript = Transcript {
            text: "hello world".into(),
            segments: vec![TranscriptSegment {
                start_ms: 0,
                end_ms: 900,
                text: "hello world".into(),
            }],
        };
        let json = serde_json::to_string(&transcript).unwrap();
        let back: Transcript = serde_json::from_str(&json).unwrap();
        assert_eq!(back, transcript);
    }

    #[test]
    fn speech_error_displays_context() {
        assert_eq!(
            SpeechError::Unsupported.to_string(),
            "speech operation is not supported"
        );
        assert_eq!(
            SpeechError::Provider("boom".into()).to_string(),
            "speech provider error: boom"
        );
        assert_eq!(
            SpeechError::InvalidRequest("bad".into()).to_string(),
            "invalid speech request: bad"
        );
    }
}
