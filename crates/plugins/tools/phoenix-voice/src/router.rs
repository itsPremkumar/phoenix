use axum::body::Body;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

use crate::{LocalSpeech, MAX_AUDIO_BYTES};

/// State for the plugin's speech routes. `speech` is `None` when no local
/// engine was configured; the handlers then answer 501 instead of pretending.
#[derive(Clone, Default)]
pub struct VoiceApiState {
    pub speech: Option<LocalSpeech>,
}

impl std::fmt::Debug for VoiceApiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VoiceApiState")
            .field("speech_configured", &self.speech.is_some())
            .finish()
    }
}

#[derive(Debug, Deserialize)]
pub struct SynthesizeRequest {
    pub text: String,
    pub voice: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TranscribeRequest {
    pub audio_base64: String,
}

/// Typed failure for the plugin's speech routes. Each variant owns its HTTP
/// status so handlers never build responses from bare status/string tuples.
#[derive(Debug, thiserror::Error)]
enum VoiceApiError {
    #[error("{0}")]
    BadRequest(String),
    #[error("the audio payload is larger than the {MAX_AUDIO_BYTES}-byte limit")]
    PayloadTooLarge,
    #[error(
        "no local speech engine is configured; set tools.speech_local and tools.speech_models_dir"
    )]
    NotConfigured,
    #[error("{0}")]
    BadGateway(String),
    #[error("{0}")]
    Internal(String),
}

impl IntoResponse for VoiceApiError {
    fn into_response(self) -> Response {
        let status = match &self {
            VoiceApiError::BadRequest(_) => StatusCode::BAD_REQUEST,
            VoiceApiError::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            VoiceApiError::NotConfigured => StatusCode::NOT_IMPLEMENTED,
            VoiceApiError::BadGateway(_) => StatusCode::BAD_GATEWAY,
            VoiceApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (status, self.to_string()).into_response()
    }
}

/// Longest base64 audio payload accepted before decoding: `MAX_AUDIO_BYTES`
/// expanded by the 4-characters-per-3-bytes encoding ratio.
fn max_audio_base64_len() -> usize {
    MAX_AUDIO_BYTES.div_ceil(3) * 4
}

/// Decode an audio payload and confirm the exact byte limit: the encoded
/// length pre-check is block-aligned and can be a couple of bytes loose.
fn decode_audio_base64(encoded: &str) -> Result<Vec<u8>, VoiceApiError> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .map_err(|error| {
            VoiceApiError::BadRequest(format!("audio_base64 is not valid base64: {error}"))
        })?;
    if bytes.len() > MAX_AUDIO_BYTES {
        return Err(VoiceApiError::PayloadTooLarge);
    }
    Ok(bytes)
}

/// Router with no local engine (the honest not-configured default).
pub fn create_router() -> Router {
    create_router_with(VoiceApiState::default())
}

/// Router bound to the given speech settings.
pub fn create_router_with(state: VoiceApiState) -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/engines", get(engines_handler))
        .route("/synthesize", post(synthesize_handler))
        .route("/transcribe", post(transcribe_handler))
        .with_state(Arc::new(state))
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.voice.core",
        "tier": "multimodal_voice"
    }))
}

async fn engines_handler(State(state): State<Arc<VoiceApiState>>) -> impl IntoResponse {
    Json(json!({
        "stt_engines": ["openai_compatible", "groq", "voicebox", "local_whisper", "sherpa"],
        "tts_engines": ["openai_compatible", "voicebox", "local_piper", "sherpa"],
        "local_engine_configured": state.speech.is_some(),
        "output_format": "wav"
    }))
}

async fn synthesize_handler(
    State(state): State<Arc<VoiceApiState>>,
    Json(payload): Json<SynthesizeRequest>,
) -> Result<Response, VoiceApiError> {
    let text = payload.text.trim();
    if text.is_empty() {
        return Err(VoiceApiError::BadRequest("text cannot be empty".into()));
    }
    let Some(speech) = state.speech.as_ref() else {
        return Err(VoiceApiError::NotConfigured);
    };
    let path = std::env::temp_dir().join(format!(
        "phoenix-plugin-tts-{}.wav",
        uuid::Uuid::new_v4().simple()
    ));
    let mut config = speech.tts_config.clone();
    if let Some(voice) = payload.voice.filter(|voice| !voice.trim().is_empty()) {
        config.voice = voice;
    }
    let outcome = match speech.synthesizer.synthesize(text, &path, &config).await {
        Ok(()) => tokio::fs::read(&path)
            .await
            .map_err(|error| VoiceApiError::Internal(error.to_string())),
        Err(error) => Err(VoiceApiError::BadGateway(error.to_string())),
    };
    if let Err(error) = tokio::fs::remove_file(&path).await {
        tracing::debug!(%error, "could not remove the temporary speech file");
    }
    Response::builder()
        .header("Content-Type", "audio/wav")
        .header("X-Alpha-Engine", "sherpa")
        .header("X-Alpha-Tier", "T0")
        .body(Body::from(outcome?))
        .map_err(|error| VoiceApiError::Internal(error.to_string()))
}

async fn transcribe_handler(
    State(state): State<Arc<VoiceApiState>>,
    Json(payload): Json<TranscribeRequest>,
) -> Result<Json<Value>, VoiceApiError> {
    if payload.audio_base64.is_empty() {
        return Err(VoiceApiError::BadRequest(
            "audio_base64 cannot be empty".into(),
        ));
    }
    // Reject by encoded length before allocating the decoded buffer; base64
    // expands 3 bytes into 4 characters.
    if payload.audio_base64.len() > max_audio_base64_len() {
        return Err(VoiceApiError::PayloadTooLarge);
    }
    let Some(speech) = state.speech.as_ref() else {
        return Err(VoiceApiError::NotConfigured);
    };
    let bytes = decode_audio_base64(&payload.audio_base64)?;
    let path = std::env::temp_dir().join(format!(
        "phoenix-plugin-stt-{}.wav",
        uuid::Uuid::new_v4().simple()
    ));
    tokio::fs::write(&path, &bytes)
        .await
        .map_err(|error| VoiceApiError::Internal(error.to_string()))?;
    let outcome = speech
        .transcriber
        .transcribe(&path, &speech.stt_config)
        .await;
    if let Err(error) = tokio::fs::remove_file(&path).await {
        tracing::debug!(%error, "could not remove the temporary speech file");
    }
    let text = outcome.map_err(|error| VoiceApiError::BadGateway(error.to_string()))?;
    Ok(Json(json!({
        "status": "transcribed",
        "text": text,
        "engine": "sherpa",
        "tier": "T0"
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn transcribe(base64: String) -> VoiceApiError {
        transcribe_handler(
            State(Arc::new(VoiceApiState::default())),
            Json(TranscribeRequest {
                audio_base64: base64,
            }),
        )
        .await
        .expect_err("no engine is configured")
    }

    /// Regression: the encoded payload is rejected by length before the
    /// decode allocates an oversized buffer.
    #[tokio::test]
    async fn an_oversized_base64_audio_payload_is_refused_before_decoding() {
        let error = transcribe("A".repeat(max_audio_base64_len() + 1)).await;
        assert_eq!(
            error.into_response().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }

    /// The pre-check is block-aligned; the decoded length is still bounded
    /// exactly.
    #[test]
    fn the_decoded_audio_length_is_bounded_exactly() {
        let error = decode_audio_base64(&"A".repeat(max_audio_base64_len()))
            .expect_err("the block-aligned bound can exceed the byte limit");
        assert_eq!(
            error.into_response().status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );

        let bytes = decode_audio_base64(&"A".repeat(max_audio_base64_len() - 4))
            .expect("a payload within the limit decodes");
        assert!(bytes.len() <= MAX_AUDIO_BYTES);
    }
}
