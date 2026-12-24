//! OpenAI Realtime adapter for the frame-based live-voice contract.
//!
//! The adapter speaks the documented OpenAI Realtime WebSocket protocol:
//! microphone audio is appended as Base64 PCM16, screen frames are added as
//! `input_image` conversation items, and model output arrives as response
//! scoped audio and transcript deltas. Provider event names live only in
//! [`OpenAiRealtimeCodec`]; [`OpenAiRealtimeLiveProvider`] maps decoded events
//! onto `phoenix-speech`'s [`LiveEvent`] contract through the turn tracker in
//! [`crate::providers::live_frame`].
//!
//! Gemini Live is intentionally not implemented here: its documented protocol
//! has no client-side response-cancel event, so the contract's interrupt could
//! only be approximated by inventing one.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use phoenix_speech::{
    AudioFrame, LiveError, LiveEvent, LiveEventSource, LiveSessionConfig, LiveVoiceProvider,
    ScreenFrame, MAX_FRAME_MS,
};
use serde_json::{json, Value};
use url::{Host, Url};

use crate::providers::live_frame::{
    FrameEvent, FrameSession, FrameTransport, LiveFrameError, ResponseStatus,
};

/// Shared handle to the transport a session sends on.
type TransportHandle = Arc<dyn FrameTransport>;

/// Slot holding the session transport while it is open.
type TransportSlot = Arc<Mutex<Option<TransportHandle>>>;

/// Provider id the host matches against `tools.realtime_voice.live_provider`.
pub const OPENAI_REALTIME_PROVIDER_ID: &str = "openai-realtime";

/// Locks `mutex`, recovering the guard if another holder panicked.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Maps a contract validation failure into the adapter error.
fn invalid_request(error: LiveError) -> LiveFrameError {
    match error {
        LiveError::InvalidRequest(message) => LiveFrameError::InvalidRequest(message),
        other => LiveFrameError::InvalidRequest(other.to_string()),
    }
}

/// Connection settings for an OpenAI Realtime live-voice adapter.
///
/// The endpoint is the Realtime WebSocket URL, for example
/// `wss://api.openai.com/v1/realtime`. The model travels as the `model` query
/// parameter added by [`OpenAiRealtimeConfig::endpoint_for`]. The API key is a
/// secret: [`fmt::Debug`] hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct OpenAiRealtimeConfig {
    endpoint: String,
    api_key: String,
    voice: Option<String>,
}

impl fmt::Debug for OpenAiRealtimeConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpenAiRealtimeConfig")
            .field("endpoint", &self.endpoint)
            .field("api_key", &"[hidden]")
            .field("voice", &self.voice)
            .finish()
    }
}

impl OpenAiRealtimeConfig {
    /// Creates settings for `endpoint` authenticated with `api_key`.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::InvalidRequest`] when the endpoint is not a
    /// `ws`/`wss` URL (plaintext `ws` is accepted only for loopback hosts) or
    /// the API key is empty.
    pub fn new(
        endpoint: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Result<Self, LiveFrameError> {
        let endpoint = endpoint.into();
        let api_key = api_key.into();
        validate_endpoint(&endpoint)?;
        if api_key.trim().is_empty() {
            return Err(LiveFrameError::InvalidRequest("API key is empty".into()));
        }
        Ok(Self {
            endpoint,
            api_key,
            voice: None,
        })
    }

    /// Selects the output voice.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::InvalidRequest`] when the voice is empty.
    pub fn with_voice(mut self, voice: impl Into<String>) -> Result<Self, LiveFrameError> {
        let voice = voice.into();
        if voice.trim().is_empty() {
            return Err(LiveFrameError::InvalidRequest("voice is empty".into()));
        }
        self.voice = Some(voice);
        Ok(self)
    }

    /// Returns the configured WebSocket endpoint.
    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Returns the endpoint for `config`, adding the `model` query parameter
    /// when the configured endpoint does not already name one.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::InvalidRequest`] when the endpoint cannot be
    /// parsed as a URL.
    pub fn endpoint_for(&self, config: &LiveSessionConfig) -> Result<String, LiveFrameError> {
        let mut url = Url::parse(&self.endpoint).map_err(|error| {
            LiveFrameError::InvalidRequest(format!("endpoint is not a URL: {error}"))
        })?;
        if !url.query_pairs().any(|(key, _)| key == "model") {
            url.query_pairs_mut().append_pair("model", &config.model);
        }
        Ok(url.into())
    }

    fn api_key(&self) -> &str {
        &self.api_key
    }

    fn voice(&self) -> Option<&str> {
        self.voice.as_deref()
    }
}

/// Rejects endpoints that are not secure WebSockets (except loopback).
fn validate_endpoint(endpoint: &str) -> Result<(), LiveFrameError> {
    let url = Url::parse(endpoint).map_err(|error| {
        LiveFrameError::InvalidRequest(format!("endpoint is not a URL: {error}"))
    })?;
    match url.scheme() {
        "wss" => Ok(()),
        "ws" if is_loopback(&url) => Ok(()),
        "ws" => Err(LiveFrameError::InvalidRequest(
            "plaintext `ws` endpoints are only allowed for loopback hosts".into(),
        )),
        other => Err(LiveFrameError::InvalidRequest(format!(
            "endpoint scheme `{other}` must be `ws` or `wss`"
        ))),
    }
}

/// Returns true when the URL names the local machine.
fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// Wire codec for the OpenAI Realtime protocol.
///
/// The codec is pure: it builds client JSON events and parses server events
/// without performing I/O. Every provider-specific event name stays here, so
/// the session logic remains protocol-neutral and can be unit tested without
/// an endpoint or API key.
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenAiRealtimeCodec;

impl OpenAiRealtimeCodec {
    /// PCM sample rate the Realtime API accepts, in hertz.
    pub const PCM_SAMPLE_RATE: u32 = 24_000;

    /// Builds the initial `session.update` event for `config`.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::InvalidRequest`] when `config` violates the
    /// contract bounds or the sample rate is not
    /// [`OpenAiRealtimeCodec::PCM_SAMPLE_RATE`].
    pub fn session_update(
        &self,
        config: &LiveSessionConfig,
        voice: Option<&str>,
    ) -> Result<Value, LiveFrameError> {
        config.validate().map_err(invalid_request)?;
        if config.sample_rate != Self::PCM_SAMPLE_RATE {
            return Err(LiveFrameError::UnsupportedValue {
                field: "sample_rate",
                value: config.sample_rate.to_string(),
            });
        }
        let format = json!({ "type": "audio/pcm", "rate": Self::PCM_SAMPLE_RATE });
        let output = match voice {
            Some(voice) => json!({ "format": format.clone(), "voice": voice }),
            None => json!({ "format": format.clone() }),
        };
        let mut session = json!({
            "type": "realtime",
            "audio": {
                "input": { "format": format },
                "output": output,
            },
        });
        if let Some(instruction) = &config.system_instruction {
            if let Some(object) = session.as_object_mut() {
                object.insert("instructions".into(), json!(instruction));
            }
        }
        Ok(json!({ "type": "session.update", "session": session }))
    }

    /// Encodes one audio chunk as `input_audio_buffer.append`.
    ///
    /// The samples are interleaved mono PCM16, sent little-endian as the
    /// Realtime API expects.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::InvalidRequest`] when the chunk violates the
    /// contract bounds (empty, oversized, wrong sample rate, or longer than
    /// [`MAX_FRAME_MS`]), or [`LiveFrameError::UnsupportedValue`] when the rate
    /// is not [`OpenAiRealtimeCodec::PCM_SAMPLE_RATE`].
    pub fn audio_append(
        &self,
        frame: &AudioFrame,
        session_sample_rate: u32,
    ) -> Result<Value, LiveFrameError> {
        frame
            .validate(session_sample_rate)
            .map_err(invalid_request)?;
        if frame.sample_rate != Self::PCM_SAMPLE_RATE {
            return Err(LiveFrameError::UnsupportedValue {
                field: "sample_rate",
                value: frame.sample_rate.to_string(),
            });
        }
        let samples = u64::try_from(frame.samples.len()).map_err(|_| {
            LiveFrameError::InvalidRequest("audio chunk length does not fit in 64 bits".into())
        })?;
        let limit_ms = u64::from(frame.sample_rate).saturating_mul(u64::from(MAX_FRAME_MS));
        if samples.saturating_mul(1_000) > limit_ms {
            return Err(LiveFrameError::InvalidRequest(format!(
                "audio chunk is longer than {MAX_FRAME_MS} ms"
            )));
        }
        let mut pcm16 = Vec::with_capacity(frame.samples.len().saturating_mul(2));
        for sample in &frame.samples {
            pcm16.extend_from_slice(&sample.to_le_bytes());
        }
        Ok(json!({ "type": "input_audio_buffer.append", "audio": BASE64.encode(pcm16) }))
    }

    /// Encodes one PNG screen frame as a user `input_image` item.
    ///
    /// The item only adds visual context; the server's turn detection decides
    /// when the model responds, so a frame never forces a reply.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::InvalidRequest`] when the frame is not a PNG
    /// or exceeds the contract size limit.
    pub fn screen_frame(&self, frame: &ScreenFrame) -> Result<Value, LiveFrameError> {
        frame.validate().map_err(invalid_request)?;
        Ok(json!({
            "type": "conversation.item.create",
            "item": {
                "type": "message",
                "role": "user",
                "content": [{
                    "type": "input_image",
                    "image_url": format!("data:image/png;base64,{}", BASE64.encode(&frame.png)),
                }],
            },
        }))
    }

    /// Encodes an interrupt as `response.cancel`.
    #[must_use]
    pub fn cancel(&self) -> Value {
        json!({ "type": "response.cancel" })
    }

    /// Decodes one provider event from `text`.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::Malformed`] when the text is not a JSON
    /// object or a known event is missing required fields, and
    /// [`LiveFrameError::UnknownEvent`] for an unrecognized event type.
    pub fn decode_text(&self, text: &str) -> Result<FrameEvent, LiveFrameError> {
        let event: Value = serde_json::from_str(text)
            .map_err(|error| LiveFrameError::Malformed(format!("event is not JSON: {error}")))?;
        self.decode(&event)
    }

    /// Decodes one provider event.
    ///
    /// Known events without contract-visible content decode to
    /// [`FrameEvent::Ignored`].
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::Malformed`] when the event is not a JSON
    /// object or a known event is missing required fields,
    /// [`LiveFrameError::UnsupportedValue`] for an unknown response status, and
    /// [`LiveFrameError::UnknownEvent`] for an unrecognized event type.
    pub fn decode(&self, event: &Value) -> Result<FrameEvent, LiveFrameError> {
        let object = event
            .as_object()
            .ok_or_else(|| LiveFrameError::Malformed("event is not a JSON object".into()))?;
        let event_type = object.get("type").and_then(Value::as_str).ok_or_else(|| {
            LiveFrameError::Malformed("event is missing string field `type`".into())
        })?;
        match event_type {
            "response.created" => Ok(FrameEvent::ResponseStarted {
                response_id: required_str(event.pointer("/response/id"), "response.id")?,
            }),
            "response.output_audio.delta" => {
                let response_id = required_str(event.get("response_id"), "response_id")?;
                let delta = required_str(event.get("delta"), "delta")?;
                let pcm16 = BASE64.decode(delta.as_bytes()).map_err(|error| {
                    LiveFrameError::Malformed(format!("audio delta is not base64: {error}"))
                })?;
                if !pcm16.chunks_exact(2).remainder().is_empty() {
                    return Err(LiveFrameError::Malformed(
                        "audio delta has an odd byte length".into(),
                    ));
                }
                Ok(FrameEvent::Audio { response_id, pcm16 })
            }
            "response.output_audio_transcript.delta" | "response.output_text.delta" => {
                Ok(FrameEvent::AssistantTranscript {
                    response_id: required_str(event.get("response_id"), "response_id")?,
                    text: required_str(event.get("delta"), "delta")?,
                    r#final: false,
                })
            }
            "response.output_audio_transcript.done" => Ok(FrameEvent::AssistantTranscript {
                response_id: required_str(event.get("response_id"), "response_id")?,
                text: required_str(event.get("transcript"), "transcript")?,
                r#final: true,
            }),
            "response.output_text.done" => Ok(FrameEvent::AssistantTranscript {
                response_id: required_str(event.get("response_id"), "response_id")?,
                text: required_str(event.get("text"), "text")?,
                r#final: true,
            }),
            "conversation.item.input_audio_transcription.delta" => Ok(FrameEvent::UserTranscript {
                text: required_str(event.get("delta"), "delta")?,
                r#final: false,
            }),
            "conversation.item.input_audio_transcription.completed" => {
                Ok(FrameEvent::UserTranscript {
                    text: required_str(event.get("transcript"), "transcript")?,
                    r#final: true,
                })
            }
            "conversation.item.input_audio_transcription.failed" => Ok(FrameEvent::Error {
                message: event
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map_or_else(
                        || "input audio transcription failed".to_owned(),
                        str::to_owned,
                    ),
            }),
            "response.done" => {
                let response_id = required_str(event.pointer("/response/id"), "response.id")?;
                let status = required_str(event.pointer("/response/status"), "response.status")?;
                let status = match status.as_str() {
                    "completed" => ResponseStatus::Completed,
                    "cancelled" => ResponseStatus::Cancelled,
                    "failed" => ResponseStatus::Failed,
                    "incomplete" => ResponseStatus::Incomplete,
                    other => {
                        return Err(LiveFrameError::UnsupportedValue {
                            field: "response.status",
                            value: other.to_owned(),
                        });
                    }
                };
                let detail = event
                    .pointer("/response/status_details/error/message")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                Ok(FrameEvent::ResponseDone {
                    response_id,
                    status,
                    detail,
                })
            }
            "input_audio_buffer.speech_started" => Ok(FrameEvent::SpeechStarted),
            "error" => Ok(FrameEvent::Error {
                message: required_str(event.pointer("/error/message"), "error.message")?,
            }),
            "session.created"
            | "session.updated"
            | "input_audio_buffer.committed"
            | "input_audio_buffer.cleared"
            | "input_audio_buffer.speech_stopped"
            | "conversation.item.added"
            | "conversation.item.created"
            | "conversation.item.done"
            | "response.output_item.added"
            | "response.output_item.done"
            | "response.content_part.added"
            | "response.content_part.done"
            | "response.output_audio.done"
            | "rate_limits.updated"
            | "output_audio_buffer.started"
            | "output_audio_buffer.stopped"
            | "output_audio_buffer.cleared" => Ok(FrameEvent::Ignored),
            other => Err(LiveFrameError::UnknownEvent {
                event_type: other.to_owned(),
            }),
        }
    }
}

/// Returns a required string field, or a malformed-event error.
fn required_str(value: Option<&Value>, field: &str) -> Result<String, LiveFrameError> {
    value
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            LiveFrameError::Malformed(format!("event is missing string field `{field}`"))
        })
}

/// OpenAI Realtime adapter for the frame-based [`LiveVoiceProvider`] contract.
///
/// This adapter is distinct from the WebRTC
/// [`crate::providers::live_voice_provider::LiveVoiceProvider`]: it streams raw
/// PCM audio and PNG frames over a Realtime WebSocket and yields turn-scoped
/// [`LiveEvent`]s. The Realtime API has no client JSON close event - the
/// session ends with the WebSocket close frame - so [`LiveVoiceProvider::close`]
/// is the only close path and is idempotent.
///
/// Opening a socket requires the `live-websocket` feature. Tests inject an
/// in-memory transport and need no endpoint or API key.
pub struct OpenAiRealtimeLiveProvider {
    config: OpenAiRealtimeConfig,
    codec: OpenAiRealtimeCodec,
    transport: TransportSlot,
    session: Arc<Mutex<FrameSession>>,
    generation: Arc<AtomicU64>,
    connect_lock: tokio::sync::Mutex<()>,
}

impl OpenAiRealtimeLiveProvider {
    /// Creates a disconnected adapter that opens its WebSocket on connect.
    #[must_use]
    pub fn new(config: OpenAiRealtimeConfig) -> Self {
        Self {
            config,
            codec: OpenAiRealtimeCodec,
            transport: Arc::new(Mutex::new(None)),
            session: Arc::new(Mutex::new(FrameSession::new())),
            generation: Arc::new(AtomicU64::new(0)),
            connect_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Creates an adapter that uses a caller-supplied transport.
    #[cfg(test)]
    pub(crate) fn with_transport(
        config: OpenAiRealtimeConfig,
        transport: Arc<dyn FrameTransport>,
    ) -> Self {
        let provider = Self::new(config);
        *lock(&provider.transport) = Some(transport);
        provider
    }

    /// Sends one already-encoded client event.
    async fn send_event(&self, event: &Value) -> Result<(), LiveError> {
        let transport = { lock(&self.transport).clone() }.ok_or(LiveError::NotConnected)?;
        transport
            .send_text(event.to_string())
            .await
            .map_err(LiveError::from)
    }
}

#[async_trait]
impl LiveVoiceProvider for OpenAiRealtimeLiveProvider {
    async fn connect(&self, config: LiveSessionConfig) -> Result<(), LiveError> {
        let _guard = self.connect_lock.lock().await;
        config.validate()?;
        if config.sample_rate != OpenAiRealtimeCodec::PCM_SAMPLE_RATE {
            return Err(LiveError::InvalidRequest(format!(
                "OpenAI Realtime requires {} hertz PCM audio, got {} hertz",
                OpenAiRealtimeCodec::PCM_SAMPLE_RATE,
                config.sample_rate
            )));
        }
        {
            let session = lock(&self.session);
            session.ensure_connectable()?;
        }
        let endpoint = self.config.endpoint_for(&config)?;
        let update = self.codec.session_update(&config, self.config.voice())?;

        let existing = { lock(&self.transport).clone() };
        let (transport, opened) = match existing {
            Some(transport) => (transport, false),
            None => (
                open_transport(&endpoint, self.config.api_key()).await?,
                true,
            ),
        };
        if let Err(error) = transport.send_text(update.to_string()).await {
            if opened {
                if let Err(close_error) = transport.close().await {
                    tracing::debug!(%close_error, "live frame transport cleanup after failed connect");
                }
            }
            return Err(error.into());
        }
        *lock(&self.transport) = Some(transport);
        lock(&self.session).mark_connected(config.sample_rate)?;
        Ok(())
    }

    async fn send_audio(&self, frame: AudioFrame) -> Result<(), LiveError> {
        let sample_rate = {
            let session = lock(&self.session);
            session.ensure_open()?;
            session.sample_rate()?
        };
        let event = self.codec.audio_append(&frame, sample_rate)?;
        self.send_event(&event).await
    }

    async fn send_frame(&self, frame: ScreenFrame) -> Result<(), LiveError> {
        {
            let session = lock(&self.session);
            session.ensure_open()?;
        }
        let event = self.codec.screen_frame(&frame)?;
        self.send_event(&event).await
    }

    fn events(&self) -> Box<dyn LiveEventSource> {
        let generation = self
            .generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        Box::new(OpenAiRealtimeEventSource {
            codec: self.codec,
            generation,
            current_generation: Arc::clone(&self.generation),
            session: Arc::clone(&self.session),
            transport: Arc::clone(&self.transport),
        })
    }

    async fn interrupt(&self) -> Result<(), LiveError> {
        let had_turn = {
            let session = lock(&self.session);
            session.has_active_turn()?
        };
        if had_turn {
            let cancel = self.codec.cancel();
            self.send_event(&cancel).await?;
        }
        lock(&self.session).interrupt()?;
        Ok(())
    }

    async fn close(&self) -> Result<(), LiveError> {
        let was_closed = {
            let mut session = lock(&self.session);
            let was_closed = session.is_closed();
            if !was_closed {
                session.close();
            }
            was_closed
        };
        if was_closed {
            return Ok(());
        }
        let transport = { lock(&self.transport).take() };
        match transport {
            Some(transport) => transport.close().await.map_err(LiveError::from),
            None => Ok(()),
        }
    }
}

/// Event source over one Realtime session.
///
/// It drains buffered contract events, then reads and decodes provider frames
/// until the session ends. A newer subscription invalidates this source.
struct OpenAiRealtimeEventSource {
    codec: OpenAiRealtimeCodec,
    generation: u64,
    current_generation: Arc<AtomicU64>,
    session: Arc<Mutex<FrameSession>>,
    transport: TransportSlot,
}

#[async_trait]
impl LiveEventSource for OpenAiRealtimeEventSource {
    async fn next_event(&mut self) -> Option<LiveEvent> {
        loop {
            if self.current_generation.load(Ordering::SeqCst) != self.generation {
                return None;
            }
            {
                let mut session = lock(&self.session);
                if let Some(event) = session.pop() {
                    return Some(event);
                }
                if session.is_closed() {
                    return None;
                }
            }
            let transport = { lock(&self.transport).clone() }?;
            match transport.recv_text().await {
                Ok(Some(text)) => {
                    let event = match self.codec.decode_text(&text) {
                        Ok(event) => event,
                        Err(error) => FrameEvent::Error {
                            message: error.to_string(),
                        },
                    };
                    let mut session = lock(&self.session);
                    if session.is_closed() {
                        continue;
                    }
                    if let Err(error) = session.route(event) {
                        tracing::debug!(%error, "live frame event refused");
                    }
                }
                Ok(None) => lock(&self.session).transport_ended(),
                Err(error) => {
                    tracing::debug!(%error, "live frame transport ended");
                    lock(&self.session).fail(&error.to_string());
                }
            }
        }
    }
}

/// Opens the production WebSocket transport.
#[cfg(feature = "live-websocket")]
async fn open_transport(endpoint: &str, api_key: &str) -> Result<TransportHandle, LiveFrameError> {
    let transport = WebSocketFrameTransport::connect(endpoint, api_key).await?;
    Ok(Arc::new(transport))
}

/// Reports the missing transport feature.
#[cfg(not(feature = "live-websocket"))]
async fn open_transport(endpoint: &str, _api_key: &str) -> Result<TransportHandle, LiveFrameError> {
    Err(LiveFrameError::InvalidRequest(format!(
        "cannot open {endpoint}: the `live-websocket` feature is disabled"
    )))
}

#[cfg(feature = "live-websocket")]
use futures::{
    stream::{SplitSink, SplitStream},
    SinkExt, StreamExt,
};
#[cfg(feature = "live-websocket")]
use tokio::net::TcpStream;
#[cfg(feature = "live-websocket")]
use tokio_tungstenite::{tungstenite::Message, MaybeTlsStream, WebSocketStream};

/// Deadline for establishing the Realtime WebSocket.
#[cfg(feature = "live-websocket")]
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// WebSocket [`FrameTransport`] backed by `tokio-tungstenite`.
#[cfg(feature = "live-websocket")]
pub struct WebSocketFrameTransport {
    sink: tokio::sync::Mutex<SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>>,
    stream: tokio::sync::Mutex<SplitStream<WebSocketStream<MaybeTlsStream<TcpStream>>>>,
}

#[cfg(feature = "live-websocket")]
impl WebSocketFrameTransport {
    /// Connects to `endpoint`, authenticating with `api_key`.
    ///
    /// # Errors
    ///
    /// Returns [`LiveFrameError::Transport`] when the URL is invalid, the
    /// connection times out, or the handshake fails.
    pub async fn connect(endpoint: &str, api_key: &str) -> Result<Self, LiveFrameError> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
        use tokio_tungstenite::tungstenite::http::HeaderValue;

        let mut request = endpoint.into_client_request().map_err(|error| {
            LiveFrameError::Transport(format!("invalid WebSocket endpoint: {error}"))
        })?;
        let authorization =
            HeaderValue::from_str(&format!("Bearer {api_key}")).map_err(|error| {
                LiveFrameError::Transport(format!("invalid authorization header: {error}"))
            })?;
        request.headers_mut().insert(AUTHORIZATION, authorization);
        let (socket, _response) =
            tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request))
                .await
                .map_err(|_| {
                    LiveFrameError::Transport("live WebSocket connection timed out".into())
                })?
                .map_err(|error| LiveFrameError::Transport(error.to_string()))?;
        let (sink, stream) = socket.split();
        Ok(Self {
            sink: tokio::sync::Mutex::new(sink),
            stream: tokio::sync::Mutex::new(stream),
        })
    }
}

#[cfg(feature = "live-websocket")]
#[async_trait]
impl FrameTransport for WebSocketFrameTransport {
    async fn send_text(&self, text: String) -> Result<(), LiveFrameError> {
        self.sink
            .lock()
            .await
            .send(Message::Text(text.into()))
            .await
            .map_err(|error| LiveFrameError::Transport(error.to_string()))
    }

    async fn recv_text(&self) -> Result<Option<String>, LiveFrameError> {
        let mut stream = self.stream.lock().await;
        loop {
            match stream.next().await {
                Some(Ok(Message::Text(text))) => return Ok(Some(text.to_string())),
                Some(Ok(Message::Binary(bytes))) => {
                    return String::from_utf8(bytes.to_vec())
                        .map(Some)
                        .map_err(|error| {
                            LiveFrameError::Transport(format!("binary frame is not UTF-8: {error}"))
                        });
                }
                Some(Ok(Message::Close(_))) | None => return Ok(None),
                Some(Ok(_)) => {}
                Some(Err(error)) => return Err(LiveFrameError::Transport(error.to_string())),
            }
        }
    }

    async fn close(&self) -> Result<(), LiveFrameError> {
        self.sink
            .lock()
            .await
            .close()
            .await
            .map_err(|error| LiveFrameError::Transport(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use phoenix_speech::{MAX_AUDIO_SAMPLES, MAX_SCREEN_FRAME_BYTES, PNG_SIGNATURE};

    use super::*;
    use crate::providers::live_frame::ScriptedFrameTransport;

    fn config() -> LiveSessionConfig {
        LiveSessionConfig {
            model: "test-realtime".into(),
            sample_rate: 24_000,
            frame_ms: 20,
            system_instruction: Some("be brief".into()),
        }
    }

    fn provider_config() -> Result<OpenAiRealtimeConfig, LiveFrameError> {
        OpenAiRealtimeConfig::new("wss://example.test/v1/realtime", "test-key")
    }

    fn audio_frame() -> AudioFrame {
        AudioFrame {
            samples: vec![1, -1],
            sample_rate: 24_000,
        }
    }

    fn screen_frame() -> ScreenFrame {
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&[1, 2, 3]);
        ScreenFrame { png, at_ms: 7 }
    }

    fn scripted_provider(
    ) -> Result<(OpenAiRealtimeLiveProvider, Arc<ScriptedFrameTransport>), LiveFrameError> {
        let transport = Arc::new(ScriptedFrameTransport::new());
        let handle: Arc<dyn FrameTransport> = transport.clone();
        let provider = OpenAiRealtimeLiveProvider::with_transport(provider_config()?, handle);
        Ok((provider, transport))
    }

    fn parse(text: &str) -> Result<Value, serde_json::Error> {
        serde_json::from_str(text)
    }

    #[test]
    fn config_requires_a_websocket_endpoint_and_key() -> Result<(), Box<dyn std::error::Error>> {
        assert!(OpenAiRealtimeConfig::new("https://example.test", "key").is_err());
        assert!(OpenAiRealtimeConfig::new("ws://example.test/realtime", "key").is_err());
        assert!(OpenAiRealtimeConfig::new("wss://example.test/realtime", "   ").is_err());
        let loopback = OpenAiRealtimeConfig::new("ws://127.0.0.1:8000/realtime", "key")?;
        assert_eq!(loopback.endpoint(), "ws://127.0.0.1:8000/realtime");
        assert!(loopback.with_voice("  ").is_err());
        Ok(())
    }

    #[test]
    fn config_debug_hides_the_api_key() -> Result<(), Box<dyn std::error::Error>> {
        let config = provider_config()?.with_voice("alloy")?;
        let debug = format!("{config:?}");
        assert!(!debug.contains("test-key"));
        assert!(debug.contains("[hidden]"));
        Ok(())
    }

    #[test]
    fn endpoint_carries_the_configured_model_once() -> Result<(), Box<dyn std::error::Error>> {
        let url = Url::parse(&provider_config()?.endpoint_for(&config())?)?;
        let models = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .filter(|(key, _)| key == "model")
            .map(|(_, value)| value)
            .collect::<Vec<_>>();
        assert_eq!(models, vec!["test-realtime".to_string()]);

        let configured =
            OpenAiRealtimeConfig::new("wss://example.test/v1/realtime?model=deployed", "key")?;
        let endpoint = configured.endpoint_for(&config())?;
        assert!(endpoint.contains("model=deployed"));
        assert!(!endpoint.contains("test-realtime"));
        Ok(())
    }

    #[test]
    fn session_update_declares_model_audio_and_voice() -> Result<(), Box<dyn std::error::Error>> {
        let update = OpenAiRealtimeCodec.session_update(&config(), Some("alloy"))?;
        assert_eq!(update["type"], "session.update");
        assert_eq!(update["session"]["type"], "realtime");
        assert_eq!(
            update["session"]["audio"]["input"]["format"],
            json!({ "type": "audio/pcm", "rate": 24_000 })
        );
        assert_eq!(update["session"]["audio"]["output"]["voice"], "alloy");
        assert_eq!(update["session"]["instructions"], "be brief");

        let bare = LiveSessionConfig {
            system_instruction: None,
            ..config()
        };
        let update = OpenAiRealtimeCodec.session_update(&bare, None)?;
        assert!(update["session"].get("instructions").is_none());
        assert!(update["session"]["audio"]["output"].get("voice").is_none());
        Ok(())
    }

    #[test]
    fn session_update_rejects_unsupported_sample_rates() {
        let mut unsupported = config();
        unsupported.sample_rate = 16_000;
        assert!(matches!(
            OpenAiRealtimeCodec.session_update(&unsupported, None),
            Err(LiveFrameError::UnsupportedValue {
                field: "sample_rate",
                ..
            })
        ));

        let mut invalid = config();
        invalid.model = String::new();
        assert!(OpenAiRealtimeCodec.session_update(&invalid, None).is_err());
    }

    #[test]
    fn audio_append_encodes_pcm16_and_enforces_bounds() -> Result<(), Box<dyn std::error::Error>> {
        let event = OpenAiRealtimeCodec.audio_append(&audio_frame(), 24_000)?;
        assert_eq!(event["type"], "input_audio_buffer.append");
        let encoded = event["audio"].as_str().ok_or("audio is not a string")?;
        assert_eq!(BASE64.decode(encoded)?, vec![1, 0, 0xff, 0xff]);

        let mismatched = AudioFrame {
            samples: vec![1],
            sample_rate: 16_000,
        };
        assert!(matches!(
            OpenAiRealtimeCodec.audio_append(&mismatched, 24_000),
            Err(LiveFrameError::InvalidRequest(_))
        ));

        let empty = AudioFrame {
            samples: Vec::new(),
            sample_rate: 24_000,
        };
        assert!(OpenAiRealtimeCodec.audio_append(&empty, 24_000).is_err());

        let oversized = AudioFrame {
            samples: vec![0; MAX_AUDIO_SAMPLES + 1],
            sample_rate: 24_000,
        };
        assert!(OpenAiRealtimeCodec
            .audio_append(&oversized, 24_000)
            .is_err());

        let too_long = AudioFrame {
            samples: vec![0; 24_001],
            sample_rate: 24_000,
        };
        assert!(matches!(
            OpenAiRealtimeCodec.audio_append(&too_long, 24_000),
            Err(LiveFrameError::InvalidRequest(_))
        ));
        Ok(())
    }

    #[test]
    fn screen_frame_encodes_a_png_data_url_and_enforces_bounds(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let frame = screen_frame();
        let event = OpenAiRealtimeCodec.screen_frame(&frame)?;
        assert_eq!(event["type"], "conversation.item.create");
        assert_eq!(event["item"]["content"][0]["type"], "input_image");
        let image = event["item"]["content"][0]["image_url"]
            .as_str()
            .ok_or("image_url is not a string")?;
        let encoded = image
            .strip_prefix("data:image/png;base64,")
            .ok_or("image is not a PNG data URL")?;
        assert_eq!(BASE64.decode(encoded)?, frame.png);

        let not_png = ScreenFrame {
            png: vec![0, 1, 2],
            at_ms: 0,
        };
        assert!(matches!(
            OpenAiRealtimeCodec.screen_frame(&not_png),
            Err(LiveFrameError::InvalidRequest(_))
        ));

        let mut oversized = PNG_SIGNATURE.to_vec();
        oversized.resize(MAX_SCREEN_FRAME_BYTES + 1, 0);
        assert!(matches!(
            OpenAiRealtimeCodec.screen_frame(&ScreenFrame {
                png: oversized,
                at_ms: 0,
            }),
            Err(LiveFrameError::InvalidRequest(_))
        ));
        Ok(())
    }

    #[test]
    fn decodes_response_audio_and_transcripts() -> Result<(), Box<dyn std::error::Error>> {
        let codec = OpenAiRealtimeCodec;
        assert_eq!(
            codec.decode(&json!({ "type": "response.created", "response": { "id": "resp_1" } }))?,
            FrameEvent::ResponseStarted {
                response_id: "resp_1".into()
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "response.output_audio.delta", "response_id": "resp_1", "delta": "AQA=" })
            )?,
            FrameEvent::Audio {
                response_id: "resp_1".into(),
                pcm16: vec![1, 0],
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "response.output_audio_transcript.delta", "response_id": "resp_1", "delta": "hel" })
            )?,
            FrameEvent::AssistantTranscript {
                response_id: "resp_1".into(),
                text: "hel".into(),
                r#final: false,
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "response.output_audio_transcript.done", "response_id": "resp_1", "transcript": "hello" })
            )?,
            FrameEvent::AssistantTranscript {
                response_id: "resp_1".into(),
                text: "hello".into(),
                r#final: true,
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "response.output_text.delta", "response_id": "resp_1", "delta": "hi" })
            )?,
            FrameEvent::AssistantTranscript {
                response_id: "resp_1".into(),
                text: "hi".into(),
                r#final: false,
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "conversation.item.input_audio_transcription.delta", "item_id": "item_1", "delta": "hel" })
            )?,
            FrameEvent::UserTranscript {
                text: "hel".into(),
                r#final: false,
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "conversation.item.input_audio_transcription.completed", "item_id": "item_1", "transcript": "hello" })
            )?,
            FrameEvent::UserTranscript {
                text: "hello".into(),
                r#final: true,
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "response.done", "response": { "id": "resp_1", "status": "completed" } })
            )?,
            FrameEvent::ResponseDone {
                response_id: "resp_1".into(),
                status: ResponseStatus::Completed,
                detail: None,
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "response.done", "response": { "id": "resp_1", "status": "cancelled" } })
            )?,
            FrameEvent::ResponseDone {
                response_id: "resp_1".into(),
                status: ResponseStatus::Cancelled,
                detail: None,
            }
        );
        assert_eq!(
            codec.decode(
                &json!({ "type": "response.done", "response": { "id": "resp_1", "status": "failed", "status_details": { "error": { "message": "boom" } } } })
            )?,
            FrameEvent::ResponseDone {
                response_id: "resp_1".into(),
                status: ResponseStatus::Failed,
                detail: Some("boom".into()),
            }
        );
        Ok(())
    }

    #[test]
    fn known_lifecycle_events_are_ignored_or_mapped() -> Result<(), Box<dyn std::error::Error>> {
        let codec = OpenAiRealtimeCodec;
        for event in [
            json!({ "type": "session.created" }),
            json!({ "type": "rate_limits.updated" }),
            json!({ "type": "input_audio_buffer.speech_stopped" }),
        ] {
            assert_eq!(codec.decode(&event)?, FrameEvent::Ignored);
        }
        assert_eq!(
            codec.decode(&json!({ "type": "input_audio_buffer.speech_started" }))?,
            FrameEvent::SpeechStarted
        );
        assert_eq!(
            codec.decode(&json!({ "type": "error", "error": { "message": "boom" } }))?,
            FrameEvent::Error {
                message: "boom".into()
            }
        );
        Ok(())
    }

    #[test]
    fn malformed_provider_events_are_typed_errors() {
        let codec = OpenAiRealtimeCodec;
        assert!(matches!(
            codec.decode_text("not json"),
            Err(LiveFrameError::Malformed(_))
        ));
        assert!(matches!(
            codec.decode(&json!({ "no_type": true })),
            Err(LiveFrameError::Malformed(_))
        ));
        assert!(matches!(
            codec.decode(&json!([1, 2])),
            Err(LiveFrameError::Malformed(_))
        ));
        assert!(matches!(
            codec.decode(&json!({ "type": "future.event" })),
            Err(LiveFrameError::UnknownEvent { .. })
        ));
        assert!(matches!(
            codec.decode(&json!({ "type": "response.output_audio.delta", "delta": "AQA=" })),
            Err(LiveFrameError::Malformed(_))
        ));
        assert!(matches!(
            codec.decode(
                &json!({ "type": "response.output_audio.delta", "response_id": "resp_1", "delta": "!!!" })
            ),
            Err(LiveFrameError::Malformed(_))
        ));
        assert!(matches!(
            codec.decode(
                &json!({ "type": "response.output_audio.delta", "response_id": "resp_1", "delta": "AQ==" })
            ),
            Err(LiveFrameError::Malformed(_))
        ));
        assert!(matches!(
            codec.decode(&json!({ "type": "response.done", "response": { "id": "resp_1", "status": "weird" } })),
            Err(LiveFrameError::UnsupportedValue { .. })
        ));
        assert!(matches!(
            codec.decode(&json!({ "type": "error", "error": {} })),
            Err(LiveFrameError::Malformed(_))
        ));
    }

    #[tokio::test]
    async fn connect_sends_session_update_and_yields_ready(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (provider, transport) = scripted_provider()?;
        provider.connect(config()).await?;
        let outgoing = transport.outgoing();
        let update = parse(outgoing.first().ok_or("no outgoing event")?)?;
        assert_eq!(update["type"], "session.update");
        assert_eq!(
            update["session"]["audio"]["input"]["format"],
            json!({ "type": "audio/pcm", "rate": 24_000 })
        );
        assert_eq!(update["session"]["instructions"], "be brief");

        assert!(matches!(
            provider.connect(config()).await,
            Err(LiveError::InvalidRequest(_))
        ));

        let mut events = provider.events();
        assert_eq!(events.next_event().await, Some(LiveEvent::Ready));
        Ok(())
    }

    #[tokio::test]
    async fn connect_rejects_unsupported_audio_configuration(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (provider, transport) = scripted_provider()?;
        let mut unsupported = config();
        unsupported.sample_rate = 16_000;
        assert!(matches!(
            provider.connect(unsupported).await,
            Err(LiveError::InvalidRequest(_))
        ));
        let mut invalid = config();
        invalid.model = String::new();
        assert!(matches!(
            provider.connect(invalid).await,
            Err(LiveError::InvalidRequest(_))
        ));
        assert!(transport.outgoing().is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn operations_before_connect_are_refused() -> Result<(), Box<dyn std::error::Error>> {
        let (provider, _transport) = scripted_provider()?;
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
    }

    #[tokio::test]
    async fn oversized_audio_and_invalid_frames_never_reach_the_socket(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (provider, transport) = scripted_provider()?;
        provider.connect(config()).await?;
        let oversized = AudioFrame {
            samples: vec![0; MAX_AUDIO_SAMPLES + 1],
            sample_rate: 24_000,
        };
        assert!(matches!(
            provider.send_audio(oversized).await,
            Err(LiveError::InvalidRequest(_))
        ));
        let not_png = ScreenFrame {
            png: vec![1, 2, 3],
            at_ms: 0,
        };
        assert!(matches!(
            provider.send_frame(not_png).await,
            Err(LiveError::InvalidRequest(_))
        ));
        assert_eq!(transport.outgoing().len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn valid_audio_and_frames_are_encoded_on_the_socket(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (provider, transport) = scripted_provider()?;
        provider.connect(config()).await?;
        provider.send_audio(audio_frame()).await?;
        provider.send_frame(screen_frame()).await?;
        let outgoing = transport.outgoing();
        let audio = parse(outgoing.get(1).ok_or("missing audio event")?)?;
        assert_eq!(audio["type"], "input_audio_buffer.append");
        let image = parse(outgoing.get(2).ok_or("missing image event")?)?;
        assert_eq!(image["type"], "conversation.item.create");
        Ok(())
    }

    #[tokio::test]
    async fn stale_turn_events_do_not_surface() -> Result<(), Box<dyn std::error::Error>> {
        let (provider, transport) = scripted_provider()?;
        provider.connect(config()).await?;
        transport.push_incoming(r#"{"type":"response.created","response":{"id":"resp_1"}}"#);
        transport.push_incoming(
            r#"{"type":"response.output_audio.delta","response_id":"resp_1","delta":"AQA="}"#,
        );
        transport.push_incoming(
            r#"{"type":"response.done","response":{"id":"resp_1","status":"completed"}}"#,
        );
        transport.push_incoming(
            r#"{"type":"response.output_audio.delta","response_id":"resp_1","delta":"AgA="}"#,
        );
        transport.push_incoming(r#"{"type":"response.created","response":{"id":"resp_2"}}"#);
        transport.push_incoming(
            r#"{"type":"response.output_audio.delta","response_id":"resp_2","delta":"AwA="}"#,
        );

        let mut events = provider.events();
        assert_eq!(events.next_event().await, Some(LiveEvent::Ready));
        let first = events.next_event().await.ok_or("missing first audio")?;
        assert!(matches!(first, LiveEvent::Audio(frame) if frame.samples == vec![1]));
        assert_eq!(events.next_event().await, Some(LiveEvent::TurnComplete));
        let second = events.next_event().await.ok_or("missing second audio")?;
        assert!(matches!(second, LiveEvent::Audio(frame) if frame.samples == vec![3]));
        Ok(())
    }

    #[tokio::test]
    async fn interrupt_sends_cancel_and_drops_pending_output(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (provider, transport) = scripted_provider()?;
        provider.connect(config()).await?;
        transport.push_incoming(r#"{"type":"response.created","response":{"id":"resp_1"}}"#);
        transport.push_incoming(
            r#"{"type":"response.output_audio.delta","response_id":"resp_1","delta":"AQA="}"#,
        );
        transport.push_incoming(
            r#"{"type":"response.output_audio.delta","response_id":"resp_1","delta":"AgA="}"#,
        );

        let mut events = provider.events();
        assert_eq!(events.next_event().await, Some(LiveEvent::Ready));
        let first = events.next_event().await.ok_or("missing first audio")?;
        assert!(matches!(first, LiveEvent::Audio(frame) if frame.samples == vec![1]));

        provider.interrupt().await?;
        let outgoing = transport.outgoing();
        let cancel = parse(outgoing.last().ok_or("no cancel event")?)?;
        assert_eq!(cancel["type"], "response.cancel");
        assert_eq!(events.next_event().await, Some(LiveEvent::Interrupted));

        // A second interrupt has no active turn and sends nothing.
        let sent = transport.outgoing().len();
        provider.interrupt().await?;
        assert_eq!(transport.outgoing().len(), sent);

        assert_eq!(events.next_event().await, Some(LiveEvent::Closed));
        assert_eq!(events.next_event().await, None);
        Ok(())
    }

    #[tokio::test]
    async fn close_is_idempotent_and_refuses_later_events() -> Result<(), Box<dyn std::error::Error>>
    {
        let (provider, transport) = scripted_provider()?;
        provider.connect(config()).await?;
        transport.push_incoming(
            r#"{"type":"response.output_audio.delta","response_id":"resp_1","delta":"AQA="}"#,
        );
        provider.close().await?;
        provider.close().await?;
        assert_eq!(transport.close_calls(), 1);

        assert_eq!(
            provider.send_audio(audio_frame()).await,
            Err(LiveError::Closed)
        );
        assert_eq!(
            provider.send_frame(screen_frame()).await,
            Err(LiveError::Closed)
        );
        assert_eq!(provider.interrupt().await, Err(LiveError::Closed));

        // Buffered output and later provider frames are never delivered.
        let mut events = provider.events();
        assert_eq!(events.next_event().await, Some(LiveEvent::Closed));
        assert_eq!(events.next_event().await, None);
        Ok(())
    }

    #[tokio::test]
    async fn malformed_provider_events_surface_as_errors() -> Result<(), Box<dyn std::error::Error>>
    {
        let (provider, transport) = scripted_provider()?;
        provider.connect(config()).await?;
        transport.push_incoming(r#"{"type":"future.event"}"#);
        transport.push_incoming("not json");

        let mut events = provider.events();
        assert_eq!(events.next_event().await, Some(LiveEvent::Ready));
        match events.next_event().await {
            Some(LiveEvent::Error(message)) => assert!(message.contains("future.event")),
            other => return Err(format!("expected an unknown-event error, got {other:?}").into()),
        }
        match events.next_event().await {
            Some(LiveEvent::Error(message)) => assert!(message.contains("JSON")),
            other => return Err(format!("expected a malformed-event error, got {other:?}").into()),
        }
        assert_eq!(events.next_event().await, Some(LiveEvent::Closed));
        Ok(())
    }

    #[tokio::test]
    async fn a_new_subscription_replaces_the_previous_source(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (provider, _transport) = scripted_provider()?;
        provider.connect(config()).await?;
        let mut first = provider.events();
        let mut second = provider.events();
        assert_eq!(first.next_event().await, None);
        assert_eq!(second.next_event().await, Some(LiveEvent::Ready));
        Ok(())
    }
}
