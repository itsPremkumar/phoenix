//! Voice Plugin API Routes.
//!
//! Provides namespaced HTTP endpoints for Phoenix Voice services:
//! `/api/plugins/phoenix.voice.core/v1/*`

use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct VoiceApiState;

#[derive(Debug, Deserialize)]
pub struct SynthesizeRequest {
    pub text: String,
    pub voice: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TranscribeRequest {
    pub audio_base64: String,
}

pub fn create_router() -> Router {
    let state = Arc::new(VoiceApiState);

    Router::new()
        .route("/health", get(health_check))
        .route("/engines", get(engines_handler))
        .route("/synthesize", post(synthesize_handler))
        .route("/transcribe", post(transcribe_handler))
        .with_state(state)
}

async fn health_check() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "plugin": "phoenix.voice.core",
        "tier": "multimodal_voice"
    }))
}

async fn engines_handler() -> impl IntoResponse {
    Json(json!({
        "stt_engines": ["openai_compatible", "groq", "voicebox", "local_whisper"],
        "tts_engines": ["openai_compatible", "elevenlabs", "voicebox"],
        "output_format": "ogg/opus"
    }))
}

async fn synthesize_handler(
    Json(payload): Json<SynthesizeRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.text.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "text cannot be empty".into()));
    }
    Ok(Json(json!({
        "status": "synthesized",
        "voice": payload.voice.unwrap_or_else(|| "default".into()),
        "format": "ogg/opus",
        "chars": payload.text.len()
    })))
}

async fn transcribe_handler(
    Json(payload): Json<TranscribeRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if payload.audio_base64.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "audio_base64 cannot be empty".into(),
        ));
    }
    Ok(Json(json!({
        "status": "transcribed",
        "text": "Transcription placeholder",
        "timestamp": chrono::Utc::now().to_rfc3339()
    })))
}
