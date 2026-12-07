#![forbid(unsafe_code)]
//! Speech and voice foundations for Phoenix.
//!
//! This crate defines the provider contracts, a deterministic provider
//! registry, and pure helpers for command-backed TTS and voice-mode handling.
//! It performs no network calls, opens no audio devices, and spawns no
//! processes.

mod command_tts;
mod registry;
mod types;
mod voice_mode;

pub use command_tts::{build_command, parse_audio_output, CommandTtsProvider};
pub use registry::{ProviderCapability, SpeechCapability, SpeechRegistry};
pub use types::{
    AudioClip, SpeechError, SpeechProvider, SttRequest, Transcript, TranscriptSegment, TtsRequest,
    VoiceConfig,
};
pub use voice_mode::{wake_word_matches, VoiceMode};
