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

use crate::LocalSpeech;

/// State for the plugin's speech routes. `speech` is `None` when no local
/// engine was configured; the handlers then answer 501 instead of pretending.
#[derive(Clone, Default)]
pub struct VoiceApiState {
    pub speech: Option<LocalSpeech>,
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

fn not_configured() -> (StatusCode, String) {
    (
        StatusCode::NOT_IMPLEMENTED,
        "no local speech engine is configured; set tools.speech_local and tools.speech_models_dir"
            .into(),
    )
}

async fn synthesize_handler(
    State(state): State<Arc<VoiceApiState>>,
    Json(payload): Json<SynthesizeRequest>,
) -> Result<Response, (StatusCode, String)> {
    let text = payload.text.trim();
    if text.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "text cannot be empty".into()));
    }
    let Some(speech) = state.speech.as_ref() else {
        return Err(not_configured());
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
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string())),
        Err(error) => Err((StatusCode::BAD_GATEWAY, error.to_string())),
    };
    if let Err(error) = tokio::fs::remove_file(&path).await {
        tracing::debug!(%error, "could not remove the temporary speech file");
    }
    Response::builder()
        .header("Content-Type", "audio/wav")
        .header("X-Alpha-Engine", "sherpa")
        .header("X-Alpha-Tier", "T0")
        .body(Body::from(outcome?))
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
}

async fn transcribe_handler(
    State(state): State<Arc<VoiceApiState>>,
    Json(payload): Json<TranscribeRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.audio_base64.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "audio_base64 cannot be empty".into(),
        ));
    }
    let Some(speech) = state.speech.as_ref() else {
        return Err(not_configured());
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload.audio_base64.as_bytes())
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                format!("audio_base64 is not valid base64: {error}"),
            )
        })?;
    let path = std::env::temp_dir().join(format!(
        "phoenix-plugin-stt-{}.wav",
        uuid::Uuid::new_v4().simple()
    ));
    tokio::fs::write(&path, &bytes)
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    let outcome = speech.transcriber.transcribe(&path, &speech.stt_config).await;
    if let Err(error) = tokio::fs::remove_file(&path).await {
        tracing::debug!(%error, "could not remove the temporary speech file");
    }
    let text = outcome.map_err(|error| (StatusCode::BAD_GATEWAY, error.to_string()))?;
    Ok(Json(json!({
        "status": "transcribed",
        "text": text,
        "engine": "sherpa",
        "tier": "T0"
    })))
}
