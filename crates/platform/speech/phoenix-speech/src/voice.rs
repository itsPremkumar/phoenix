//! Provider-agnostic live-voice session contract.
//!
//! A live session streams microphone audio and screen frames to a realtime
//! model and receives audio, transcripts, and turn events back. This module
//! defines the contract, its request bounds, and a deterministic in-memory
//! provider for session tests; provider adapters live in plugin crates and own
//! the transport.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// Lowest audio sample rate a live session accepts, in hertz.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Highest audio sample rate a live session accepts, in hertz.
pub const MAX_SAMPLE_RATE: u32 = 48_000;
/// Shortest audio frame a live session accepts, in milliseconds.
pub const MIN_FRAME_MS: u32 = 10;
/// Longest audio frame a live session accepts, in milliseconds.
pub const MAX_FRAME_MS: u32 = 1_000;
/// Most interleaved samples one audio chunk may carry.
pub const MAX_AUDIO_SAMPLES: usize = 96_000;
/// Largest PNG screen frame accepted, in bytes.
pub const MAX_SCREEN_FRAME_BYTES: usize = 4 * 1024 * 1024;
/// Largest model identifier accepted, in bytes.
pub const MAX_MODEL_ID_BYTES: usize = 128;
/// Largest system instruction accepted, in bytes.
pub const MAX_SYSTEM_INSTRUCTION_BYTES: usize = 32 * 1024;
/// Largest transcript or error text accepted in one event, in bytes.
pub const MAX_EVENT_TEXT_BYTES: usize = 8 * 1024;
/// Most unread events one session may buffer.
pub const MAX_PENDING_EVENTS: usize = 1_024;
/// PNG signature every screen frame must start with.
pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// Identifier of one model reply turn in a live session.
///
/// A turn id is opaque, monotonically increasing within a session, and valid
/// only while its turn is current. Completing, interrupting, or closing the
/// turn makes every older id stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TurnId(u64);

impl TurnId {
    /// First turn id handed out by a fresh session.
    pub const FIRST: Self = Self(1);

    /// Returns the numeric value, for logs and assertions.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for TurnId {
    /// Wrap a raw turn number.
    ///
    /// Turn ids are opaque to callers; this exists so adapters that receive a
    /// numeric id from a provider can allocate one without going through the
    /// type's serde representation.
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl fmt::Display for TurnId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// Configuration for one live-voice session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveSessionConfig {
    /// Provider model identifier that runs the session.
    pub model: String,
    /// Audio sample rate in hertz used for capture and playback.
    pub sample_rate: u32,
    /// Length of one audio frame in milliseconds.
    pub frame_ms: u32,
    /// Optional system instruction that shapes the session.
    pub system_instruction: Option<String>,
}

impl LiveSessionConfig {
    /// Checks every bound a provider enforces before a session connects.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::InvalidRequest`] when the model id is empty or
    /// longer than [`MAX_MODEL_ID_BYTES`], the sample rate is outside
    /// [`MIN_SAMPLE_RATE`]..=[`MAX_SAMPLE_RATE`], the frame length is outside
    /// [`MIN_FRAME_MS`]..=[`MAX_FRAME_MS`], or the system instruction exceeds
    /// [`MAX_SYSTEM_INSTRUCTION_BYTES`].
    pub fn validate(&self) -> Result<(), LiveError> {
        if self.model.trim().is_empty() {
            return Err(LiveError::InvalidRequest(
                "model identifier is empty".into(),
            ));
        }
        if self.model.len() > MAX_MODEL_ID_BYTES {
            return Err(LiveError::InvalidRequest(format!(
                "model identifier exceeds {MAX_MODEL_ID_BYTES} bytes"
            )));
        }
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&self.sample_rate) {
            return Err(LiveError::InvalidRequest(format!(
                "sample rate {} is outside {MIN_SAMPLE_RATE}..={MAX_SAMPLE_RATE} hertz",
                self.sample_rate
            )));
        }
        if !(MIN_FRAME_MS..=MAX_FRAME_MS).contains(&self.frame_ms) {
            return Err(LiveError::InvalidRequest(format!(
                "frame length {} ms is outside {MIN_FRAME_MS}..={MAX_FRAME_MS} ms",
                self.frame_ms
            )));
        }
        if let Some(instruction) = &self.system_instruction {
            if instruction.len() > MAX_SYSTEM_INSTRUCTION_BYTES {
                return Err(LiveError::InvalidRequest(format!(
                    "system instruction exceeds {MAX_SYSTEM_INSTRUCTION_BYTES} bytes"
                )));
            }
        }
        Ok(())
    }
}

/// One chunk of audio as interleaved signed 16-bit samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFrame {
    /// Interleaved signed 16-bit PCM samples.
    pub samples: Vec<i16>,
    /// Sample rate in hertz.
    pub sample_rate: u32,
}

impl AudioFrame {
    /// Validates this chunk against the session sample rate.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::InvalidRequest`] when the chunk carries no
    /// samples, more than [`MAX_AUDIO_SAMPLES`] samples, a sample rate outside
    /// [`MIN_SAMPLE_RATE`]..=[`MAX_SAMPLE_RATE`], or a rate that differs from
    /// `session_sample_rate`.
    pub fn validate(&self, session_sample_rate: u32) -> Result<(), LiveError> {
        if self.samples.is_empty() {
            return Err(LiveError::InvalidRequest(
                "audio chunk has no samples".into(),
            ));
        }
        if self.samples.len() > MAX_AUDIO_SAMPLES {
            return Err(LiveError::InvalidRequest(format!(
                "audio chunk has {} samples, over the {MAX_AUDIO_SAMPLES} limit",
                self.samples.len()
            )));
        }
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&self.sample_rate) {
            return Err(LiveError::InvalidRequest(format!(
                "audio sample rate {} is outside {MIN_SAMPLE_RATE}..={MAX_SAMPLE_RATE} hertz",
                self.sample_rate
            )));
        }
        if self.sample_rate != session_sample_rate {
            return Err(LiveError::InvalidRequest(format!(
                "audio sample rate {} does not match the session rate {session_sample_rate}",
                self.sample_rate
            )));
        }
        Ok(())
    }
}

/// One screen frame captured from the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenFrame {
    /// PNG-encoded image bytes.
    pub png: Vec<u8>,
    /// Capture time in milliseconds since the session started.
    pub at_ms: u64,
}

impl ScreenFrame {
    /// Validates this frame's encoding and size.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::InvalidRequest`] when the payload does not start
    /// with [`PNG_SIGNATURE`] or is larger than [`MAX_SCREEN_FRAME_BYTES`].
    pub fn validate(&self) -> Result<(), LiveError> {
        if !self.png.starts_with(&PNG_SIGNATURE) {
            return Err(LiveError::InvalidRequest(
                "screen frame is not a PNG".into(),
            ));
        }
        if self.png.len() > MAX_SCREEN_FRAME_BYTES {
            return Err(LiveError::InvalidRequest(format!(
                "screen frame has {} bytes, over the {MAX_SCREEN_FRAME_BYTES} limit",
                self.png.len()
            )));
        }
        Ok(())
    }
}

/// One event produced by a live session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveEvent {
    /// The session is connected and ready for input.
    Ready,
    /// Model audio output that should be played back.
    Audio(AudioFrame),
    /// Transcript text, partial or final.
    Transcript {
        /// Recognized text.
        text: String,
        /// True when the text is final and will not be revised.
        r#final: bool,
    },
    /// The model finished the current turn.
    TurnComplete,
    /// The model was interrupted and its pending output is discarded.
    Interrupted,
    /// The session failed with this message.
    Error(String),
    /// The session closed and no further events follow.
    Closed,
}

/// Errors produced by live-voice providers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LiveError {
    /// The provider does not support live voice.
    #[error("live voice is not supported")]
    Unsupported,
    /// No session is connected.
    #[error("live voice session is not connected")]
    NotConnected,
    /// The session was already closed.
    #[error("live voice session is closed")]
    Closed,
    /// The provider reported an error.
    #[error("live voice provider error: {0}")]
    Provider(String),
    /// The turn id is no longer current.
    #[error("live voice turn {0} is no longer current")]
    StaleTurn(TurnId),
    /// The request is not valid for this provider.
    #[error("invalid live voice request: {0}")]
    InvalidRequest(String),
}

/// Async source of [`LiveEvent`]s for one session.
///
/// Implementations are returned by [`LiveVoiceProvider::events`]. The source
/// yields `None` once the session ended and every buffered event was read.
#[async_trait]
pub trait LiveEventSource: Send {
    /// Waits for the next event.
    ///
    /// Returns `None` when the session ended and no events remain.
    async fn next_event(&mut self) -> Option<LiveEvent>;
}

/// A realtime voice provider that accepts audio and screen frames and emits
/// [`LiveEvent`]s.
///
/// Implementations own the transport; this crate only defines the contract.
/// The API route's wake-word, STT, and TTS path stays separate: a live session
/// is used only when a live provider is configured.
#[async_trait]
pub trait LiveVoiceProvider: Send + Sync {
    /// Opens a session with `config`.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::Closed`] when the provider was closed, or
    /// [`LiveError`] when the transport cannot connect.
    async fn connect(&self, config: LiveSessionConfig) -> Result<(), LiveError>;

    /// Sends one chunk of microphone audio.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::NotConnected`] when no session is open, or
    /// [`LiveError`] when the transport rejects the frame.
    async fn send_audio(&self, frame: AudioFrame) -> Result<(), LiveError>;

    /// Sends one screen frame for visual grounding.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::NotConnected`] when no session is open, or
    /// [`LiveError`] when the transport rejects the frame.
    async fn send_frame(&self, frame: ScreenFrame) -> Result<(), LiveError>;

    /// Subscribes to session events.
    ///
    /// Only one subscription is active at a time; calling this again returns a
    /// fresh source and drops the previous one.
    #[must_use]
    fn events(&self) -> Box<dyn LiveEventSource>;

    /// Interrupts model output so pending audio is discarded.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::NotConnected`] when no session is open, or
    /// [`LiveError`] when the transport rejects the request.
    async fn interrupt(&self) -> Result<(), LiveError>;

    /// Closes the session and releases the transport.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError`] when the transport cannot be closed.
    async fn close(&self) -> Result<(), LiveError>;
}

/// One buffered event and the turn that produced it, if any.
#[derive(Debug)]
struct PendingEvent {
    turn: Option<TurnId>,
    event: LiveEvent,
}

/// Shared state of one [`InMemoryLiveProvider`].
#[derive(Debug, Default)]
struct MemoryState {
    config: Option<LiveSessionConfig>,
    connected: bool,
    closed: bool,
    closed_delivered: bool,
    next_turn: u64,
    turn: Option<TurnId>,
    pending: VecDeque<PendingEvent>,
    sent_audio: Vec<AudioFrame>,
    sent_frames: Vec<ScreenFrame>,
    interrupts: u64,
}

impl MemoryState {
    /// Rejects work unless a session is connected and not closed.
    fn ensure_open(&self) -> Result<(), LiveError> {
        if self.closed {
            Err(LiveError::Closed)
        } else if self.connected {
            Ok(())
        } else {
            Err(LiveError::NotConnected)
        }
    }

    fn sample_rate(&self) -> Result<u32, LiveError> {
        self.config
            .as_ref()
            .map(|config| config.sample_rate)
            .ok_or(LiveError::NotConnected)
    }

    fn begin_turn(&mut self) -> Result<TurnId, LiveError> {
        self.ensure_open()?;
        if let Some(turn) = self.turn {
            return Err(LiveError::InvalidRequest(format!(
                "turn {turn} is still open"
            )));
        }
        let next = self
            .next_turn
            .checked_add(1)
            .ok_or_else(|| LiveError::InvalidRequest("turn counter exhausted".into()))?;
        self.next_turn = next;
        let turn = TurnId(next);
        self.turn = Some(turn);
        Ok(turn)
    }

    fn push_reply(&mut self, turn: TurnId, event: LiveEvent) -> Result<(), LiveError> {
        self.ensure_open()?;
        if self.turn != Some(turn) {
            return Err(LiveError::StaleTurn(turn));
        }
        let sample_rate = self.sample_rate()?;
        match &event {
            LiveEvent::Ready => return Err(provider_event("ready")),
            LiveEvent::Interrupted => return Err(provider_event("interrupted")),
            LiveEvent::Closed => return Err(provider_event("closed")),
            LiveEvent::Audio(frame) => frame.validate(sample_rate)?,
            LiveEvent::Transcript { text, .. } => validate_event_text(text, "transcript")?,
            LiveEvent::Error(message) => validate_event_text(message, "error")?,
            LiveEvent::TurnComplete => {}
        }
        if self.pending.len() >= MAX_PENDING_EVENTS {
            return Err(LiveError::InvalidRequest(
                "live voice event queue is full".into(),
            ));
        }
        let ends_turn = matches!(&event, LiveEvent::TurnComplete);
        self.pending.push_back(PendingEvent {
            turn: Some(turn),
            event,
        });
        if ends_turn {
            self.turn = None;
        }
        Ok(())
    }

    fn interrupt(&mut self, requested: Option<TurnId>) -> Result<(), LiveError> {
        self.ensure_open()?;
        let current = self.turn;
        if let Some(turn) = requested {
            if current != Some(turn) {
                return Err(LiveError::StaleTurn(turn));
            }
        }
        self.interrupts = self.interrupts.saturating_add(1);
        if let Some(turn) = current {
            self.pending.retain(|pending| pending.turn != Some(turn));
            self.turn = None;
            self.pending.push_back(PendingEvent {
                turn: None,
                event: LiveEvent::Interrupted,
            });
        }
        Ok(())
    }
}

fn provider_event(name: &str) -> LiveError {
    LiveError::InvalidRequest(format!(
        "`{name}` is emitted by the provider and cannot be queued"
    ))
}

fn validate_event_text(text: &str, what: &str) -> Result<(), LiveError> {
    if text.trim().is_empty() {
        return Err(LiveError::InvalidRequest(format!("{what} text is empty")));
    }
    if text.len() > MAX_EVENT_TEXT_BYTES {
        return Err(LiveError::InvalidRequest(format!(
            "{what} text exceeds {MAX_EVENT_TEXT_BYTES} bytes"
        )));
    }
    Ok(())
}

/// Locks `state`, recovering the guard if another holder panicked.
fn lock(state: &Mutex<MemoryState>) -> MutexGuard<'_, MemoryState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Deterministic in-memory [`LiveVoiceProvider`] for desktop session tests.
///
/// It enforces the same request bounds as a transport-backed provider, records
/// accepted audio and screen frames for assertions, and yields scripted reply
/// events. Every reply belongs to a [`TurnId`]: after a turn completes, is
/// interrupted, or the session closes, its id is stale and further replies for
/// it are rejected with [`LiveError::StaleTurn`].
///
/// The provider performs no I/O, opens no devices, and keeps everything in
/// memory: no audio, image, or key material outlives the process.
#[derive(Debug, Default)]
pub struct InMemoryLiveProvider {
    state: Arc<Mutex<MemoryState>>,
}

impl InMemoryLiveProvider {
    /// Creates a disconnected provider.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens a new reply turn and returns its id.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::Closed`] after [`LiveVoiceProvider::close`],
    /// [`LiveError::NotConnected`] before [`LiveVoiceProvider::connect`], or
    /// [`LiveError::InvalidRequest`] when the previous turn is still open.
    pub fn begin_turn(&self) -> Result<TurnId, LiveError> {
        lock(&self.state).begin_turn()
    }

    /// Queues one scripted model reply event for `turn`.
    ///
    /// Only model-produced events are accepted: [`LiveEvent::Audio`],
    /// [`LiveEvent::Transcript`], [`LiveEvent::TurnComplete`] and
    /// [`LiveEvent::Error`]. Provider-produced events ([`LiveEvent::Ready`],
    /// [`LiveEvent::Interrupted`], [`LiveEvent::Closed`]) are rejected.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::Closed`] after close, [`LiveError::NotConnected`]
    /// before connect, [`LiveError::StaleTurn`] when `turn` is not current, or
    /// [`LiveError::InvalidRequest`] when the event payload or the buffered
    /// event count exceeds its bound.
    pub fn push_reply(&self, turn: TurnId, event: LiveEvent) -> Result<(), LiveError> {
        lock(&self.state).push_reply(turn, event)
    }

    /// Interrupts `turn`, discarding its pending output.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::Closed`] after close, [`LiveError::NotConnected`]
    /// before connect, or [`LiveError::StaleTurn`] when `turn` is no longer
    /// current.
    pub fn interrupt_turn(&self, turn: TurnId) -> Result<(), LiveError> {
        lock(&self.state).interrupt(Some(turn))
    }

    /// Returns the turn that is currently open, if any.
    #[must_use]
    pub fn current_turn(&self) -> Option<TurnId> {
        lock(&self.state).turn
    }

    /// Returns the audio chunks accepted so far.
    #[must_use]
    pub fn sent_audio(&self) -> Vec<AudioFrame> {
        lock(&self.state).sent_audio.clone()
    }

    /// Returns the screen frames accepted so far.
    #[must_use]
    pub fn sent_frames(&self) -> Vec<ScreenFrame> {
        lock(&self.state).sent_frames.clone()
    }

    /// Returns how many interrupts were accepted.
    #[must_use]
    pub fn interrupts(&self) -> u64 {
        lock(&self.state).interrupts
    }

    /// Returns how many events wait to be read.
    #[must_use]
    pub fn pending_events(&self) -> usize {
        lock(&self.state).pending.len()
    }

    /// Returns true once [`LiveVoiceProvider::close`] ran.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        lock(&self.state).closed
    }

    /// Returns true between connect and close.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        lock(&self.state).connected
    }

    /// Returns the configuration accepted by connect, while the session is open.
    #[must_use]
    pub fn config(&self) -> Option<LiveSessionConfig> {
        lock(&self.state).config.clone()
    }
}

#[async_trait]
impl LiveVoiceProvider for InMemoryLiveProvider {
    async fn connect(&self, config: LiveSessionConfig) -> Result<(), LiveError> {
        let mut state = lock(&self.state);
        if state.closed {
            return Err(LiveError::Closed);
        }
        if state.connected {
            return Err(LiveError::InvalidRequest(
                "live voice session is already connected".into(),
            ));
        }
        config.validate()?;
        state.config = Some(config);
        state.connected = true;
        state.pending.push_back(PendingEvent {
            turn: None,
            event: LiveEvent::Ready,
        });
        Ok(())
    }

    async fn send_audio(&self, frame: AudioFrame) -> Result<(), LiveError> {
        let mut state = lock(&self.state);
        state.ensure_open()?;
        let sample_rate = state.sample_rate()?;
        frame.validate(sample_rate)?;
        state.sent_audio.push(frame);
        Ok(())
    }

    async fn send_frame(&self, frame: ScreenFrame) -> Result<(), LiveError> {
        let mut state = lock(&self.state);
        state.ensure_open()?;
        frame.validate()?;
        state.sent_frames.push(frame);
        Ok(())
    }

    fn events(&self) -> Box<dyn LiveEventSource> {
        Box::new(InMemoryEventSource {
            state: Arc::clone(&self.state),
        })
    }

    async fn interrupt(&self) -> Result<(), LiveError> {
        lock(&self.state).interrupt(None)
    }

    async fn close(&self) -> Result<(), LiveError> {
        let mut state = lock(&self.state);
        state.closed = true;
        state.connected = false;
        state.config = None;
        state.turn = None;
        state.pending.clear();
        Ok(())
    }
}

/// Event stream returned by [`InMemoryLiveProvider`].
///
/// It yields buffered events in order, then one [`LiveEvent::Closed`] after the
/// session closed, then `None` forever.
#[derive(Debug)]
pub struct InMemoryEventSource {
    state: Arc<Mutex<MemoryState>>,
}

#[async_trait]
impl LiveEventSource for InMemoryEventSource {
    async fn next_event(&mut self) -> Option<LiveEvent> {
        let mut state = lock(&self.state);
        if let Some(pending) = state.pending.pop_front() {
            return Some(pending.event);
        }
        if state.closed && !state.closed_delivered {
            state.closed_delivered = true;
            return Some(LiveEvent::Closed);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::future::Future;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use super::*;

    /// Drive `future` to completion on the current thread.
    ///
    /// The fake provider only ever produces ready futures, but this stays a
    /// correct minimal executor so a future that pends on another thread is
    /// still driven instead of spun on.
    fn block_on<F: Future>(future: F) -> F::Output {
        use std::sync::Arc;
        use std::task::{Context, Poll, Wake, Waker};
        use std::thread::{self, Thread};

        struct ThreadWaker(Thread);

        impl Wake for ThreadWaker {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }

        let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
        let mut context = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(output) => return output,
                Poll::Pending => thread::park(),
            }
        }
    }

    /// Lock `mutex`, recovering the guard if a test panicked while holding it.
    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn config() -> LiveSessionConfig {
        LiveSessionConfig {
            model: "test-live".into(),
            sample_rate: 16_000,
            frame_ms: 20,
            system_instruction: Some("be brief".into()),
        }
    }

    fn audio_frame() -> AudioFrame {
        AudioFrame {
            samples: vec![1, -1, 2, -2],
            sample_rate: 16_000,
        }
    }

    fn screen_frame() -> ScreenFrame {
        ScreenFrame {
            png: vec![0x89, b'P', b'N', b'G'],
            at_ms: 42,
        }
    }

    #[derive(Debug, Default)]
    struct FakeState {
        config: Option<LiveSessionConfig>,
        connected: bool,
        closed: bool,
        scripted: VecDeque<LiveEvent>,
        sent_audio: Vec<AudioFrame>,
        sent_frames: Vec<ScreenFrame>,
        interrupts: usize,
    }

    /// Deterministic [`LiveVoiceProvider`] for tests.
    #[derive(Debug, Default)]
    struct FakeLiveProvider {
        state: Arc<Mutex<FakeState>>,
    }

    impl FakeLiveProvider {
        #[must_use]
        fn new() -> Self {
            Self::default()
        }

        /// Queue one event for [`LiveVoiceProvider::events`] to yield.
        fn script(&self, event: LiveEvent) {
            lock(&self.state).scripted.push_back(event);
        }

        #[must_use]
        fn config(&self) -> Option<LiveSessionConfig> {
            lock(&self.state).config.clone()
        }

        #[must_use]
        fn sent_audio(&self) -> Vec<AudioFrame> {
            lock(&self.state).sent_audio.clone()
        }

        #[must_use]
        fn sent_frames(&self) -> Vec<ScreenFrame> {
            lock(&self.state).sent_frames.clone()
        }

        #[must_use]
        fn interrupts(&self) -> usize {
            lock(&self.state).interrupts
        }

        #[must_use]
        fn is_closed(&self) -> bool {
            lock(&self.state).closed
        }
    }

    /// Event source handed out by [`FakeLiveProvider::events`].
    #[derive(Debug)]
    struct FakeEventSource {
        state: Arc<Mutex<FakeState>>,
    }

    #[async_trait]
    impl LiveEventSource for FakeEventSource {
        async fn next_event(&mut self) -> Option<LiveEvent> {
            lock(&self.state).scripted.pop_front()
        }
    }

    /// Reject an operation unless a session is connected and not closed.
    fn ensure_open(state: &FakeState) -> Result<(), LiveError> {
        if state.closed {
            Err(LiveError::Closed)
        } else if !state.connected {
            Err(LiveError::NotConnected)
        } else {
            Ok(())
        }
    }

    #[async_trait]
    impl LiveVoiceProvider for FakeLiveProvider {
        async fn connect(&self, config: LiveSessionConfig) -> Result<(), LiveError> {
            let mut state = lock(&self.state);
            if state.closed {
                return Err(LiveError::Closed);
            }
            state.config = Some(config);
            state.connected = true;
            Ok(())
        }

        async fn send_audio(&self, frame: AudioFrame) -> Result<(), LiveError> {
            let mut state = lock(&self.state);
            ensure_open(&state)?;
            state.sent_audio.push(frame);
            Ok(())
        }

        async fn send_frame(&self, frame: ScreenFrame) -> Result<(), LiveError> {
            let mut state = lock(&self.state);
            ensure_open(&state)?;
            state.sent_frames.push(frame);
            Ok(())
        }

        fn events(&self) -> Box<dyn LiveEventSource> {
            Box::new(FakeEventSource {
                state: Arc::clone(&self.state),
            })
        }

        async fn interrupt(&self) -> Result<(), LiveError> {
            let mut state = lock(&self.state);
            ensure_open(&state)?;
            state.interrupts += 1;
            Ok(())
        }

        async fn close(&self) -> Result<(), LiveError> {
            let mut state = lock(&self.state);
            state.closed = true;
            state.connected = false;
            Ok(())
        }
    }

    #[test]
    fn session_config_serde_roundtrip() -> Result<(), Box<dyn std::error::Error>> {
        let config = config();
        let json = serde_json::to_string(&config)?;
        let back: LiveSessionConfig = serde_json::from_str(&json)?;
        assert_eq!(back, config);
        Ok(())
    }

    #[test]
    fn live_error_displays_context() {
        assert_eq!(
            LiveError::Unsupported.to_string(),
            "live voice is not supported"
        );
        assert_eq!(
            LiveError::NotConnected.to_string(),
            "live voice session is not connected"
        );
        assert_eq!(
            LiveError::Closed.to_string(),
            "live voice session is closed"
        );
        assert_eq!(
            LiveError::Provider("boom".into()).to_string(),
            "live voice provider error: boom"
        );
        assert_eq!(
            LiveError::InvalidRequest("bad".into()).to_string(),
            "invalid live voice request: bad"
        );
    }

    #[test]
    fn fake_connect_records_config() -> Result<(), LiveError> {
        block_on(async {
            let provider = FakeLiveProvider::new();
            provider.connect(config()).await?;
            assert_eq!(provider.config(), Some(config()));
            Ok(())
        })
    }

    #[test]
    fn fake_records_audio_frames_and_interrupts() -> Result<(), LiveError> {
        block_on(async {
            let provider = FakeLiveProvider::new();
            provider.connect(config()).await?;
            provider.send_audio(audio_frame()).await?;
            provider.send_frame(screen_frame()).await?;
            provider.interrupt().await?;

            assert_eq!(provider.sent_audio(), vec![audio_frame()]);
            assert_eq!(provider.sent_frames(), vec![screen_frame()]);
            assert_eq!(provider.interrupts(), 1);
            Ok(())
        })
    }

    #[test]
    fn fake_events_are_yielded_in_order_and_then_end() {
        let provider = FakeLiveProvider::new();
        let events = [
            LiveEvent::Ready,
            LiveEvent::Transcript {
                text: "hel".into(),
                r#final: false,
            },
            LiveEvent::Audio(audio_frame()),
            LiveEvent::Transcript {
                text: "hello".into(),
                r#final: true,
            },
            LiveEvent::TurnComplete,
            LiveEvent::Interrupted,
            LiveEvent::Error("lost connection".into()),
        ];
        for event in &events {
            provider.script(event.clone());
        }

        let mut source = provider.events();
        for expected in &events {
            assert_eq!(block_on(source.next_event()).as_ref(), Some(expected));
        }
        assert_eq!(block_on(source.next_event()), None);
    }

    #[test]
    fn fake_rejects_operations_before_connect() -> Result<(), LiveError> {
        block_on(async {
            let provider = FakeLiveProvider::new();
            assert_eq!(
                provider.send_audio(audio_frame()).await,
                Err(LiveError::NotConnected)
            );
            assert_eq!(
                provider.send_frame(screen_frame()).await,
                Err(LiveError::NotConnected)
            );
            assert_eq!(provider.interrupt().await, Err(LiveError::NotConnected));
            Ok(())
        })
    }

    #[test]
    fn fake_rejects_operations_after_close() -> Result<(), LiveError> {
        block_on(async {
            let provider = FakeLiveProvider::new();
            provider.connect(config()).await?;
            provider.close().await?;
            assert!(provider.is_closed());

            assert_eq!(provider.connect(config()).await, Err(LiveError::Closed));
            assert_eq!(
                provider.send_audio(audio_frame()).await,
                Err(LiveError::Closed)
            );
            assert_eq!(
                provider.send_frame(screen_frame()).await,
                Err(LiveError::Closed)
            );
            assert_eq!(provider.interrupt().await, Err(LiveError::Closed));
            // Closing an already closed session stays a no-op.
            provider.close().await?;
            Ok(())
        })
    }

    fn valid_screen_frame() -> ScreenFrame {
        let mut png = PNG_SIGNATURE.to_vec();
        png.resize(64, 0);
        ScreenFrame { png, at_ms: 7 }
    }

    #[test]
    fn stale_turn_error_displays_the_turn() -> Result<(), LiveError> {
        assert_eq!(TurnId::FIRST.to_string(), "1");
        assert_eq!(TurnId::FIRST.get(), 1);
        assert_eq!(
            LiveError::StaleTurn(TurnId::FIRST).to_string(),
            "live voice turn 1 is no longer current"
        );
        Ok(())
    }

    #[test]
    fn session_config_validation_enforces_bounds() -> Result<(), LiveError> {
        config().validate()?;

        let mut invalid = config();
        invalid.model = "   ".into();
        assert!(invalid.validate().is_err());

        invalid = config();
        invalid.model = "m".repeat(MAX_MODEL_ID_BYTES + 1);
        assert!(invalid.validate().is_err());

        invalid = config();
        invalid.sample_rate = MIN_SAMPLE_RATE - 1;
        assert!(invalid.validate().is_err());

        invalid = config();
        invalid.sample_rate = MAX_SAMPLE_RATE + 1;
        assert!(invalid.validate().is_err());

        invalid = config();
        invalid.frame_ms = MIN_FRAME_MS - 1;
        assert!(invalid.validate().is_err());

        invalid = config();
        invalid.frame_ms = MAX_FRAME_MS + 1;
        assert!(invalid.validate().is_err());

        invalid = config();
        invalid.system_instruction = Some("x".repeat(MAX_SYSTEM_INSTRUCTION_BYTES + 1));
        assert!(invalid.validate().is_err());
        Ok(())
    }

    #[test]
    fn audio_frame_validation_enforces_bounds() -> Result<(), LiveError> {
        audio_frame().validate(16_000)?;

        let empty = AudioFrame {
            samples: Vec::new(),
            sample_rate: 16_000,
        };
        assert!(empty.validate(16_000).is_err());

        let oversized = AudioFrame {
            samples: vec![0; MAX_AUDIO_SAMPLES + 1],
            sample_rate: 16_000,
        };
        assert!(oversized.validate(16_000).is_err());

        let out_of_range = AudioFrame {
            samples: vec![1],
            sample_rate: MAX_SAMPLE_RATE + 1,
        };
        assert!(out_of_range.validate(MAX_SAMPLE_RATE + 1).is_err());

        let mismatched = AudioFrame {
            samples: vec![1],
            sample_rate: 8_000,
        };
        assert!(mismatched.validate(16_000).is_err());
        Ok(())
    }

    #[test]
    fn screen_frame_validation_requires_png_and_bound() -> Result<(), LiveError> {
        valid_screen_frame().validate()?;
        assert!(screen_frame().validate().is_err());

        let mut oversized = PNG_SIGNATURE.to_vec();
        oversized.resize(MAX_SCREEN_FRAME_BYTES + 1, 0);
        let oversized_frame = ScreenFrame {
            png: oversized,
            at_ms: 0,
        };
        assert!(oversized_frame.validate().is_err());
        Ok(())
    }

    #[test]
    fn in_memory_connect_validates_config_and_emits_ready() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            let invalid = LiveSessionConfig {
                sample_rate: 1,
                ..config()
            };
            assert!(provider.connect(invalid).await.is_err());
            assert!(!provider.is_connected());

            provider.connect(config()).await?;
            assert!(provider.is_connected());
            assert_eq!(provider.config(), Some(config()));

            let mut events = provider.events();
            assert_eq!(block_on(events.next_event()), Some(LiveEvent::Ready));
            Ok(())
        })
    }

    #[test]
    fn in_memory_rejects_second_connect_until_close() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            provider.connect(config()).await?;
            assert!(matches!(
                provider.connect(config()).await,
                Err(LiveError::InvalidRequest(_))
            ));
            provider.close().await?;
            assert_eq!(provider.connect(config()).await, Err(LiveError::Closed));
            Ok(())
        })
    }

    #[test]
    fn in_memory_rejects_oversized_audio() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            provider.connect(config()).await?;

            let oversized = AudioFrame {
                samples: vec![0; MAX_AUDIO_SAMPLES + 1],
                sample_rate: 16_000,
            };
            assert!(matches!(
                provider.send_audio(oversized).await,
                Err(LiveError::InvalidRequest(_))
            ));
            assert!(provider.sent_audio().is_empty());

            let turn = provider.begin_turn()?;
            let oversized_reply = LiveEvent::Audio(AudioFrame {
                samples: vec![0; MAX_AUDIO_SAMPLES + 1],
                sample_rate: 16_000,
            });
            assert!(matches!(
                provider.push_reply(turn, oversized_reply),
                Err(LiveError::InvalidRequest(_))
            ));
            Ok(())
        })
    }

    #[test]
    fn in_memory_rejects_oversized_screen_frame() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            provider.connect(config()).await?;

            let mut png = PNG_SIGNATURE.to_vec();
            png.resize(MAX_SCREEN_FRAME_BYTES + 1, 0);
            assert!(matches!(
                provider.send_frame(ScreenFrame { png, at_ms: 0 }).await,
                Err(LiveError::InvalidRequest(_))
            ));
            assert!(provider.sent_frames().is_empty());
            Ok(())
        })
    }

    #[test]
    fn in_memory_rejects_malformed_screen_frame() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            provider.connect(config()).await?;

            assert!(matches!(
                provider.send_frame(screen_frame()).await,
                Err(LiveError::InvalidRequest(_))
            ));
            provider.send_frame(valid_screen_frame()).await?;
            assert_eq!(provider.sent_frames(), vec![valid_screen_frame()]);
            Ok(())
        })
    }

    #[test]
    fn in_memory_interrupt_drops_pending_turn() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            provider.connect(config()).await?;
            let turn = provider.begin_turn()?;
            provider.push_reply(
                turn,
                LiveEvent::Transcript {
                    text: "par".into(),
                    r#final: false,
                },
            )?;
            provider.push_reply(turn, LiveEvent::Audio(audio_frame()))?;
            assert_eq!(provider.pending_events(), 3);

            provider.interrupt().await?;
            assert_eq!(provider.interrupts(), 1);
            assert_eq!(provider.current_turn(), None);
            assert_eq!(provider.pending_events(), 2);

            let mut events = provider.events();
            assert_eq!(block_on(events.next_event()), Some(LiveEvent::Ready));
            assert_eq!(block_on(events.next_event()), Some(LiveEvent::Interrupted));
            assert_eq!(block_on(events.next_event()), None);
            Ok(())
        })
    }

    #[test]
    fn in_memory_rejects_stale_turn_ids() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            provider.connect(config()).await?;

            let first = provider.begin_turn()?;
            provider.push_reply(first, LiveEvent::TurnComplete)?;
            assert!(matches!(
                provider.push_reply(first, LiveEvent::TurnComplete),
                Err(LiveError::StaleTurn(stale)) if stale == first
            ));
            assert!(matches!(
                provider.interrupt_turn(first),
                Err(LiveError::StaleTurn(stale)) if stale == first
            ));

            let second = provider.begin_turn()?;
            assert!(second > first);
            provider.interrupt_turn(second)?;
            assert!(matches!(
                provider.push_reply(second, LiveEvent::TurnComplete),
                Err(LiveError::StaleTurn(stale)) if stale == second
            ));
            Ok(())
        })
    }

    #[test]
    fn in_memory_rejects_queueing_provider_events() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            provider.connect(config()).await?;
            let turn = provider.begin_turn()?;
            for event in [LiveEvent::Ready, LiveEvent::Interrupted, LiveEvent::Closed] {
                assert!(matches!(
                    provider.push_reply(turn, event),
                    Err(LiveError::InvalidRequest(_))
                ));
            }
            Ok(())
        })
    }

    #[test]
    fn in_memory_rejects_events_after_close() -> Result<(), LiveError> {
        block_on(async {
            let provider = InMemoryLiveProvider::new();
            provider.connect(config()).await?;
            let turn = provider.begin_turn()?;
            provider.push_reply(turn, LiveEvent::TurnComplete)?;
            provider.close().await?;
            provider.close().await?;

            assert!(provider.is_closed());
            assert_eq!(
                provider.send_audio(audio_frame()).await,
                Err(LiveError::Closed)
            );
            assert_eq!(
                provider.send_frame(valid_screen_frame()).await,
                Err(LiveError::Closed)
            );
            assert_eq!(provider.interrupt().await, Err(LiveError::Closed));
            assert_eq!(provider.begin_turn(), Err(LiveError::Closed));
            assert_eq!(
                provider.push_reply(turn, LiveEvent::TurnComplete),
                Err(LiveError::Closed)
            );
            assert_eq!(provider.interrupt_turn(turn), Err(LiveError::Closed));

            let mut events = provider.events();
            assert_eq!(block_on(events.next_event()), Some(LiveEvent::Closed));
            assert_eq!(block_on(events.next_event()), None);
            Ok(())
        })
    }
}
