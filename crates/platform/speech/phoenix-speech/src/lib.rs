#![forbid(unsafe_code)]
//! Speech and voice foundations for Phoenix.
//!
//! This crate defines the provider contracts, a deterministic provider
//! registry, pure helpers for command-backed TTS and voice-mode handling, and
//! the provider-agnostic live-voice session contract used by the desktop voice
//! pipeline. It performs no network calls, opens no audio devices, and spawns
//! no processes.

mod command_tts;
mod registry;
mod types;
mod voice;
mod voice_mode;

pub use command_tts::{build_command, parse_audio_output, CommandTtsProvider};
pub use registry::{ProviderCapability, SpeechCapability, SpeechRegistry};
pub use types::{
    AudioClip, SpeechError, SpeechProvider, SttRequest, Transcript, TranscriptSegment, TtsRequest,
    VoiceConfig,
};
pub use voice::{
    AudioFrame, InMemoryEventSource, InMemoryLiveProvider, LiveError, LiveEvent, LiveEventSource,
    LiveSessionConfig, LiveVoiceProvider, ScreenFrame, TurnId, MAX_AUDIO_SAMPLES,
    MAX_EVENT_TEXT_BYTES, MAX_FRAME_MS, MAX_MODEL_ID_BYTES, MAX_PENDING_EVENTS, MAX_SAMPLE_RATE,
    MAX_SCREEN_FRAME_BYTES, MAX_SYSTEM_INSTRUCTION_BYTES, MIN_FRAME_MS, MIN_SAMPLE_RATE,
    PNG_SIGNATURE,
};
pub use voice_mode::{wake_word_matches, VoiceMode};
