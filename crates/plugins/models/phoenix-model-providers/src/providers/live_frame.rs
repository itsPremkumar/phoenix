//! Provider-neutral frame transport and turn tracking for live-voice sessions.
//!
//! The frame contract in `phoenix-speech` streams microphone audio and screen
//! frames to a realtime model and receives turn-scoped output back. This
//! module supplies the transport seam a provider adapter drives and the turn
//! tracker that maps a provider turn identifier onto a
//! [`TurnId`], so output for a finished turn can never surface as current.

use std::collections::VecDeque;
use std::error::Error;
use std::fmt;

#[cfg(test)]
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use phoenix_speech::{
    AudioFrame, LiveError, LiveEvent, TurnId, MAX_AUDIO_SAMPLES, MAX_EVENT_TEXT_BYTES,
    MAX_PENDING_EVENTS,
};

/// Bidirectional text transport used by a live frame session.
///
/// Implementations deliver provider JSON events as text frames. The
/// production transport is a WebSocket; tests use an in-memory duplex. Every
/// method takes `&self` so a session can send audio while another task awaits
/// the next provider event.
#[async_trait]
pub trait FrameTransport: Send + Sync {
    /// Sends one text frame to the provider.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::Transport`] when the socket is closed or the
    /// frame cannot be written.
    async fn send_text(&self, text: String) -> Result<(), LiveFrameError>;

    /// Receives the next text frame.
    ///
    /// Returns `Ok(None)` once the peer closed the session.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::Transport`] when the socket fails.
    async fn recv_text(&self) -> Result<Option<String>, LiveFrameError>;

    /// Closes the transport. Calling it again is a no-op.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::Transport`] when the close frame cannot be
    /// written.
    async fn close(&self) -> Result<(), LiveFrameError>;
}

/// Errors produced by the frame-session adapter and its codecs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveFrameError {
    /// The request is not valid for this provider.
    InvalidRequest(String),
    /// The transport failed.
    Transport(String),
    /// The session was already closed.
    Closed,
    /// No session is connected.
    NotConnected,
    /// The provider sent an event type the codec does not know.
    UnknownEvent {
        /// Event type reported by the provider.
        event_type: String,
    },
    /// The provider event is missing a field or has the wrong shape.
    Malformed(String),
    /// The provider event carries a value the codec cannot represent.
    UnsupportedValue {
        /// Field name in the provider event.
        field: &'static str,
        /// Value the provider sent.
        value: String,
    },
}

impl fmt::Display for LiveFrameError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(message) => {
                write!(formatter, "invalid live frame request: {message}")
            }
            Self::Transport(message) => write!(formatter, "live frame transport failed: {message}"),
            Self::Closed => formatter.write_str("live frame session is closed"),
            Self::NotConnected => formatter.write_str("live frame session is not connected"),
            Self::UnknownEvent { event_type } => {
                write!(formatter, "unknown live provider event `{event_type}`")
            }
            Self::Malformed(detail) => {
                write!(formatter, "malformed live provider event: {detail}")
            }
            Self::UnsupportedValue { field, value } => write!(
                formatter,
                "live provider event field `{field}` has unsupported value `{value}`"
            ),
        }
    }
}

impl Error for LiveFrameError {}

impl From<LiveFrameError> for LiveError {
    fn from(error: LiveFrameError) -> Self {
        match error {
            LiveFrameError::InvalidRequest(message) => Self::InvalidRequest(message),
            LiveFrameError::Transport(message) => Self::Provider(message),
            LiveFrameError::Closed => Self::Closed,
            LiveFrameError::NotConnected => Self::NotConnected,
            other => Self::Provider(other.to_string()),
        }
    }
}

/// Terminal status of one provider response turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseStatus {
    /// The model finished the turn normally.
    Completed,
    /// The turn was cancelled, for example by an interruption.
    Cancelled,
    /// The turn failed.
    Failed,
    /// The turn stopped at a limit before finishing.
    Incomplete,
}

/// Provider-neutral event decoded from one provider message.
///
/// Response-scoped variants carry the provider's response identifier; the
/// session maps it onto the current [`TurnId`] and drops events for any other
/// turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameEvent {
    /// A model response turn started.
    ResponseStarted {
        /// Provider response identifier.
        response_id: String,
    },
    /// Encoded PCM16 little-endian audio output.
    Audio {
        /// Provider response identifier.
        response_id: String,
        /// Raw PCM16 little-endian bytes.
        pcm16: Vec<u8>,
    },
    /// Model transcript text, partial or final.
    AssistantTranscript {
        /// Provider response identifier.
        response_id: String,
        /// Recognized text.
        text: String,
        /// True when the text is final.
        r#final: bool,
    },
    /// User transcript text, partial or final.
    UserTranscript {
        /// Recognized text.
        text: String,
        /// True when the text is final.
        r#final: bool,
    },
    /// A model response turn ended with this status.
    ResponseDone {
        /// Provider response identifier.
        response_id: String,
        /// Terminal status.
        status: ResponseStatus,
        /// Provider-supplied failure detail, when present.
        detail: Option<String>,
    },
    /// The provider detected user speech, which barges in on model output.
    SpeechStarted,
    /// The provider reported an error.
    Error {
        /// Error message.
        message: String,
    },
    /// A known event that carries no contract-visible content.
    Ignored,
}

/// Shortens `text` to at most [`MAX_EVENT_TEXT_BYTES`] on a character boundary.
pub(crate) fn bounded_text(text: &str) -> String {
    if text.len() <= MAX_EVENT_TEXT_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_EVENT_TEXT_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or(text).to_owned()
}

/// Converts raw PCM16 little-endian bytes into interleaved samples.
///
/// A trailing odd byte is ignored; callers that must reject it check the
/// length first.
pub(crate) fn pcm16_samples(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .filter_map(|pair| {
            let mut bytes = pair.iter().copied();
            let low = bytes.next()?;
            let high = bytes.next()?;
            Some(i16::from_le_bytes([low, high]))
        })
        .collect()
}

/// Allocates the contract turn id with numeric value `value`.
fn turn_id(value: u64) -> TurnId {
    TurnId::from(value)
}

/// One in-flight model response and its contract turn id.
#[derive(Debug)]
struct ActiveTurn {
    response_id: String,
    turn: TurnId,
}

/// One buffered event and the turn that produced it, if any.
#[derive(Debug)]
struct PendingEvent {
    turn: Option<TurnId>,
    event: LiveEvent,
}

/// Turn mapping and event buffer for one live frame session.
///
/// Provider response identifiers start a [`TurnId`]; audio and transcript
/// events for any response other than the active one are dropped as stale.
/// The session never panics on provider input and refuses work after close.
#[derive(Debug)]
pub(crate) struct FrameSession {
    connected: bool,
    closed: bool,
    closed_delivered: bool,
    sample_rate: u32,
    next_turn: u64,
    active: Option<ActiveTurn>,
    pending: VecDeque<PendingEvent>,
    stale_events: u64,
}

impl FrameSession {
    /// Creates a disconnected session.
    pub(crate) fn new() -> Self {
        Self {
            connected: false,
            closed: false,
            closed_delivered: false,
            sample_rate: 0,
            next_turn: 0,
            active: None,
            pending: VecDeque::new(),
            stale_events: 0,
        }
    }

    /// Returns true once the session closed.
    pub(crate) fn is_closed(&self) -> bool {
        self.closed
    }

    /// Rejects a connect unless the session is fresh.
    pub(crate) fn ensure_connectable(&self) -> Result<(), LiveError> {
        if self.closed {
            Err(LiveError::Closed)
        } else if self.connected {
            Err(LiveError::InvalidRequest(
                "live frame session is already connected".into(),
            ))
        } else {
            Ok(())
        }
    }

    /// Rejects work unless the session is connected and open.
    pub(crate) fn ensure_open(&self) -> Result<(), LiveError> {
        if self.closed {
            Err(LiveError::Closed)
        } else if self.connected {
            Ok(())
        } else {
            Err(LiveError::NotConnected)
        }
    }

    /// Marks the session connected at `sample_rate` and queues `Ready`.
    pub(crate) fn mark_connected(&mut self, sample_rate: u32) -> Result<(), LiveError> {
        self.ensure_connectable()?;
        self.connected = true;
        self.sample_rate = sample_rate;
        self.push(None, LiveEvent::Ready);
        Ok(())
    }

    /// Returns the negotiated sample rate while connected.
    pub(crate) fn sample_rate(&self) -> Result<u32, LiveError> {
        if self.connected {
            Ok(self.sample_rate)
        } else {
            Err(LiveError::NotConnected)
        }
    }

    /// Returns true while a model response turn is active.
    pub(crate) fn has_active_turn(&self) -> Result<bool, LiveError> {
        self.ensure_open()?;
        Ok(self.active.is_some())
    }

    /// Routes one decoded provider event into contract events.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::Closed`] after close and
    /// [`LiveError::InvalidRequest`] when the turn counter is exhausted.
    pub(crate) fn route(&mut self, event: FrameEvent) -> Result<(), LiveError> {
        if self.closed {
            return Err(LiveError::Closed);
        }
        match event {
            FrameEvent::Ignored => {}
            FrameEvent::ResponseStarted { response_id } => self.start_turn(&response_id)?,
            FrameEvent::Audio { response_id, pcm16 } => {
                let Some(turn) = self.current_turn(&response_id) else {
                    self.stale_events += 1;
                    return Ok(());
                };
                for chunk in pcm16.chunks(MAX_AUDIO_SAMPLES.saturating_mul(2)) {
                    let samples = pcm16_samples(chunk);
                    if !samples.is_empty() {
                        self.push(
                            Some(turn),
                            LiveEvent::Audio(AudioFrame {
                                samples,
                                sample_rate: self.sample_rate,
                            }),
                        );
                    }
                }
            }
            FrameEvent::AssistantTranscript {
                response_id,
                text,
                r#final,
            } => {
                let Some(turn) = self.current_turn(&response_id) else {
                    self.stale_events += 1;
                    return Ok(());
                };
                if !text.is_empty() {
                    self.push(
                        Some(turn),
                        LiveEvent::Transcript {
                            text: bounded_text(&text),
                            r#final,
                        },
                    );
                }
            }
            FrameEvent::UserTranscript { text, r#final } => {
                if !text.is_empty() {
                    self.push(
                        None,
                        LiveEvent::Transcript {
                            text: bounded_text(&text),
                            r#final,
                        },
                    );
                }
            }
            FrameEvent::ResponseDone {
                response_id,
                status,
                detail,
            } => self.finish_turn(&response_id, status, detail.as_deref()),
            FrameEvent::SpeechStarted => {
                if let Some(active) = self.active.take() {
                    self.pending
                        .retain(|pending| pending.turn != Some(active.turn));
                    self.push(None, LiveEvent::Interrupted);
                }
            }
            FrameEvent::Error { message } => {
                self.push(None, LiveEvent::Error(bounded_text(&message)));
            }
        }
        Ok(())
    }

    /// Returns the next buffered event, then one `Closed` after close.
    pub(crate) fn pop(&mut self) -> Option<LiveEvent> {
        if let Some(pending) = self.pending.pop_front() {
            return Some(pending.event);
        }
        if self.closed && !self.closed_delivered {
            self.closed_delivered = true;
            return Some(LiveEvent::Closed);
        }
        None
    }

    /// Drops the active turn's buffered output and reports the interruption.
    ///
    /// Returns true when an active turn or buffered output was discarded.
    ///
    /// # Errors
    ///
    /// Returns [`LiveError::Closed`] after close or
    /// [`LiveError::NotConnected`] before connect.
    pub(crate) fn interrupt(&mut self) -> Result<bool, LiveError> {
        self.ensure_open()?;
        let active = self.active.take();
        let dropped = match &active {
            Some(active) => {
                let before = self.pending.len();
                self.pending
                    .retain(|pending| pending.turn != Some(active.turn));
                before.saturating_sub(self.pending.len())
            }
            None => 0,
        };
        if active.is_some() || dropped > 0 {
            self.push(None, LiveEvent::Interrupted);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Records that the transport ended, keeping buffered events readable.
    pub(crate) fn transport_ended(&mut self) {
        self.connected = false;
        self.closed = true;
        self.active = None;
    }

    /// Records a transport failure before the session ends.
    pub(crate) fn fail(&mut self, message: &str) {
        self.push(None, LiveEvent::Error(bounded_text(message)));
        self.transport_ended();
    }

    /// Closes the session and discards buffered events.
    pub(crate) fn close(&mut self) {
        self.transport_ended();
        self.pending.clear();
    }

    /// Counts provider events dropped because their turn was no longer current.
    #[cfg(test)]
    pub(crate) fn stale_events(&self) -> u64 {
        self.stale_events
    }

    fn start_turn(&mut self, response_id: &str) -> Result<(), LiveError> {
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.response_id == response_id)
        {
            return Ok(());
        }
        if let Some(previous) = self.active.take() {
            self.pending
                .retain(|pending| pending.turn != Some(previous.turn));
        }
        let next = self
            .next_turn
            .checked_add(1)
            .ok_or_else(|| LiveError::InvalidRequest("turn counter exhausted".into()))?;
        self.next_turn = next;
        self.active = Some(ActiveTurn {
            response_id: response_id.to_owned(),
            turn: turn_id(next),
        });
        Ok(())
    }

    fn finish_turn(&mut self, response_id: &str, status: ResponseStatus, detail: Option<&str>) {
        let Some(active) = self.active.take() else {
            self.stale_events += 1;
            return;
        };
        if active.response_id != response_id {
            self.active = Some(active);
            self.stale_events += 1;
            return;
        }
        let turn = active.turn;
        match status {
            ResponseStatus::Completed | ResponseStatus::Incomplete => {
                self.push(Some(turn), LiveEvent::TurnComplete);
            }
            ResponseStatus::Cancelled => {
                self.pending.retain(|pending| pending.turn != Some(turn));
                self.push(None, LiveEvent::Interrupted);
            }
            ResponseStatus::Failed => {
                let message = detail.map_or_else(
                    || format!("live response {response_id} failed"),
                    str::to_owned,
                );
                self.push(Some(turn), LiveEvent::Error(bounded_text(&message)));
            }
        }
    }

    fn current_turn(&self, response_id: &str) -> Option<TurnId> {
        self.active
            .as_ref()
            .filter(|active| active.response_id == response_id)
            .map(|active| active.turn)
    }

    fn push(&mut self, turn: Option<TurnId>, event: LiveEvent) {
        if self.pending.len() >= MAX_PENDING_EVENTS {
            self.pending.pop_front();
        }
        self.pending.push_back(PendingEvent { turn, event });
    }
}

/// Locks `mutex`, recovering the guard if another holder panicked.
#[cfg(test)]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Scripted in-memory [`FrameTransport`] for adapter tests.
///
/// It records sent frames, replays queued incoming frames, and returns
/// `Ok(None)` once the script is exhausted so a test never waits on a socket.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct ScriptedFrameTransport {
    state: Mutex<ScriptedState>,
}

#[cfg(test)]
#[derive(Debug, Default)]
struct ScriptedState {
    incoming: VecDeque<String>,
    outgoing: Vec<String>,
    closed: bool,
    close_calls: u64,
}

#[cfg(test)]
impl ScriptedFrameTransport {
    /// Creates an open transport with no scripted frames.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Queues one incoming provider frame.
    pub(crate) fn push_incoming(&self, text: impl Into<String>) {
        lock(&self.state).incoming.push_back(text.into());
    }

    /// Returns every frame sent so far, in order.
    pub(crate) fn outgoing(&self) -> Vec<String> {
        lock(&self.state).outgoing.clone()
    }

    /// Returns how many times the transport was closed.
    pub(crate) fn close_calls(&self) -> u64 {
        lock(&self.state).close_calls
    }
}

#[cfg(test)]
#[async_trait]
impl FrameTransport for ScriptedFrameTransport {
    async fn send_text(&self, text: String) -> Result<(), LiveFrameError> {
        let mut state = lock(&self.state);
        if state.closed {
            return Err(LiveFrameError::Transport(
                "scripted transport is closed".into(),
            ));
        }
        state.outgoing.push(text);
        Ok(())
    }

    async fn recv_text(&self) -> Result<Option<String>, LiveFrameError> {
        Ok(lock(&self.state).incoming.pop_front())
    }

    async fn close(&self) -> Result<(), LiveFrameError> {
        let mut state = lock(&self.state);
        if !state.closed {
            state.closed = true;
            state.close_calls += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected_session() -> Result<FrameSession, Box<dyn std::error::Error>> {
        let mut session = FrameSession::new();
        session.mark_connected(24_000)?;
        Ok(session)
    }

    #[test]
    fn turn_ids_follow_the_contract_ordering() -> Result<(), Box<dyn std::error::Error>> {
        assert_eq!(turn_id(1), TurnId::FIRST);
        let second = turn_id(2);
        assert!(second > TurnId::FIRST);
        assert_eq!(second.get(), 2);
        Ok(())
    }

    #[test]
    fn connect_is_single_use_and_close_is_terminal() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = FrameSession::new();
        assert_eq!(
            session.route(FrameEvent::Ignored),
            Ok(()) // routing before connect is allowed; the transport gates sends
        );
        session.mark_connected(24_000)?;
        assert!(matches!(
            session.mark_connected(24_000),
            Err(LiveError::InvalidRequest(_))
        ));
        session.close();
        assert_eq!(session.mark_connected(24_000), Err(LiveError::Closed));
        assert_eq!(session.route(FrameEvent::Ignored), Err(LiveError::Closed));
        assert_eq!(session.interrupt(), Err(LiveError::Closed));
        Ok(())
    }

    #[test]
    fn ready_then_closed_are_delivered_once() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        assert_eq!(session.pop(), Some(LiveEvent::Ready));
        session.close();
        assert_eq!(session.pop(), Some(LiveEvent::Closed));
        assert_eq!(session.pop(), None);
        assert_eq!(session.pop(), None);
        Ok(())
    }

    #[test]
    fn turn_events_are_tagged_with_increasing_turn_ids() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        session.pop();
        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_1".into(),
        })?;
        let first = session
            .active
            .as_ref()
            .map(|active| active.turn)
            .ok_or("no active turn")?;
        assert_eq!(first, TurnId::FIRST);
        session.route(FrameEvent::Audio {
            response_id: "resp_1".into(),
            pcm16: vec![1, 0, 2, 0],
        })?;
        assert_eq!(
            session.pop(),
            Some(LiveEvent::Audio(AudioFrame {
                samples: vec![1, 2],
                sample_rate: 24_000,
            }))
        );
        session.route(FrameEvent::ResponseDone {
            response_id: "resp_1".into(),
            status: ResponseStatus::Completed,
            detail: None,
        })?;
        assert_eq!(session.pop(), Some(LiveEvent::TurnComplete));

        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_2".into(),
        })?;
        let second = session
            .active
            .as_ref()
            .map(|active| active.turn)
            .ok_or("no active turn")?;
        assert!(second > first);
        Ok(())
    }

    #[test]
    fn stale_turn_output_is_dropped() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        session.pop();
        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_1".into(),
        })?;
        session.route(FrameEvent::ResponseDone {
            response_id: "resp_1".into(),
            status: ResponseStatus::Completed,
            detail: None,
        })?;
        assert_eq!(session.pop(), Some(LiveEvent::TurnComplete));

        session.route(FrameEvent::Audio {
            response_id: "resp_1".into(),
            pcm16: vec![7, 0],
        })?;
        session.route(FrameEvent::AssistantTranscript {
            response_id: "resp_1".into(),
            text: "late".into(),
            r#final: true,
        })?;
        assert_eq!(session.pop(), None);
        assert_eq!(session.stale_events(), 2);
        Ok(())
    }

    #[test]
    fn a_late_done_for_the_previous_turn_keeps_the_current_turn()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        session.pop();
        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_1".into(),
        })?;
        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_2".into(),
        })?;
        session.route(FrameEvent::ResponseDone {
            response_id: "resp_1".into(),
            status: ResponseStatus::Completed,
            detail: None,
        })?;
        assert_eq!(session.pop(), None);
        assert_eq!(session.stale_events(), 1);
        session.route(FrameEvent::ResponseDone {
            response_id: "resp_2".into(),
            status: ResponseStatus::Completed,
            detail: None,
        })?;
        assert_eq!(session.pop(), Some(LiveEvent::TurnComplete));
        Ok(())
    }

    #[test]
    fn cancelled_turn_drops_buffered_output() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        session.pop();
        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_1".into(),
        })?;
        session.route(FrameEvent::Audio {
            response_id: "resp_1".into(),
            pcm16: vec![1, 0],
        })?;
        session.route(FrameEvent::ResponseDone {
            response_id: "resp_1".into(),
            status: ResponseStatus::Cancelled,
            detail: None,
        })?;
        assert_eq!(session.pop(), Some(LiveEvent::Interrupted));
        assert_eq!(session.pop(), None);
        Ok(())
    }

    #[test]
    fn interrupt_drops_pending_output_and_reports_once()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        session.pop();
        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_1".into(),
        })?;
        session.route(FrameEvent::Audio {
            response_id: "resp_1".into(),
            pcm16: vec![1, 0],
        })?;
        session.route(FrameEvent::Audio {
            response_id: "resp_1".into(),
            pcm16: vec![2, 0],
        })?;
        assert!(session.interrupt()?);
        assert_eq!(session.pop(), Some(LiveEvent::Interrupted));
        assert_eq!(session.pop(), None);
        assert!(!session.interrupt()?);
        Ok(())
    }

    #[test]
    fn speech_started_interrupts_the_active_turn() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        session.pop();
        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_1".into(),
        })?;
        session.route(FrameEvent::Audio {
            response_id: "resp_1".into(),
            pcm16: vec![1, 0],
        })?;
        session.route(FrameEvent::SpeechStarted)?;
        assert_eq!(session.pop(), Some(LiveEvent::Interrupted));
        assert_eq!(session.pop(), None);
        Ok(())
    }

    #[test]
    fn user_transcripts_are_not_turn_scoped() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        session.pop();
        session.route(FrameEvent::UserTranscript {
            text: "hello".into(),
            r#final: true,
        })?;
        assert_eq!(
            session.pop(),
            Some(LiveEvent::Transcript {
                text: "hello".into(),
                r#final: true,
            })
        );
        Ok(())
    }

    #[test]
    fn oversized_turn_output_is_split_at_the_contract_limit()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut session = connected_session()?;
        session.pop();
        session.route(FrameEvent::ResponseStarted {
            response_id: "resp_1".into(),
        })?;
        session.route(FrameEvent::Audio {
            response_id: "resp_1".into(),
            pcm16: vec![0; (MAX_AUDIO_SAMPLES + 1) * 2],
        })?;
        let first = session.pop().ok_or("missing first audio frame")?;
        let second = session.pop().ok_or("missing second audio frame")?;
        let LiveEvent::Audio(first) = first else {
            return Err("expected audio".into());
        };
        let LiveEvent::Audio(second) = second else {
            return Err("expected audio".into());
        };
        assert_eq!(first.samples.len(), MAX_AUDIO_SAMPLES);
        assert_eq!(second.samples.len(), 1);
        Ok(())
    }

    #[test]
    fn event_text_is_bounded_on_a_character_boundary() {
        let long = "é".repeat(MAX_EVENT_TEXT_BYTES);
        let bounded = bounded_text(&long);
        assert!(bounded.len() <= MAX_EVENT_TEXT_BYTES);
        assert!(bounded.chars().all(|character| character == 'é'));
        assert_eq!(bounded_text("short"), "short");
    }

    #[test]
    fn pcm16_decoding_ignores_a_trailing_odd_byte() {
        assert_eq!(pcm16_samples(&[1, 0, 2, 0, 3]), vec![1, 2]);
        assert_eq!(pcm16_samples(&[0xff, 0xff]), vec![-1]);
        assert!(pcm16_samples(&[]).is_empty());
    }

}
