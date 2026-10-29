//! Authenticated PCM voice transport.
//!
//! This is the transport boundary for realtime voice. It reuses Phoenix's configured STT
//! client and keeps the existing HTTP status response at the same URL. Speech endpointing is
//! bounded PCM energy detection; wake-word recognition is reported as unavailable unless a
//! dedicated engine is added and configured.

use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::extract::{
    FromRequestParts, Request, State,
    ws::{Message, WebSocket, WebSocketUpgrade},
};
use axum::http::{StatusCode, header, request::Parts};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use phoenix_identity::{Action, Principal, Resource};
use serde_json::{Value, json};

use crate::{AppState, routes::parity::office};

static ACTIVE_VOICE_SESSIONS: AtomicUsize = AtomicUsize::new(0);

pub fn router() -> Router<AppState> {
    Router::new().route("/api/multimodal/voice", get(voice_route))
}

/// Preserve the existing HTTP GET response while negotiating a WebSocket on the same path.
async fn voice_route(State(state): State<AppState>, request: Request) -> Response {
    let (mut parts, _body) = request.into_parts();
    let principal = parts
        .extensions
        .get::<Principal>()
        .cloned()
        .unwrap_or_else(Principal::anonymous);
    let is_websocket = parts
        .headers
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    if !is_websocket {
        return office::voice_status(State(state), principal).await;
    }

    if !crate::routes::browser::origin_allowed(&state, &parts) {
        return crate::api_error(StatusCode::FORBIDDEN, "WebSocket Origin is not allowed");
    }
    if let Err(response) = crate::routes::browser::require_permission(
        &state,
        &principal,
        Resource::Runs,
        Action::Create,
    ) {
        return response;
    }

    let policy = &state.config.tools.realtime_voice;
    if ACTIVE_VOICE_SESSIONS
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |active| {
            (active < policy.max_sessions).then_some(active + 1)
        })
        .is_err()
    {
        return crate::api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "voice session capacity is full",
        );
    }
    let permit = VoiceSessionPermit;
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &state).await {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let max_message_bytes = policy.max_message_bytes;
    let state_for_socket = state.clone();
    upgrade
        .max_message_size(max_message_bytes)
        .max_frame_size(max_message_bytes)
        .on_upgrade(move |socket| async move {
            let _permit = permit;
            serve_voice_socket(socket, state_for_socket, principal).await;
        })
        .into_response()
}

struct VoiceSessionPermit;

impl Drop for VoiceSessionPermit {
    fn drop(&mut self) {
        ACTIVE_VOICE_SESSIONS.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Default)]
struct Conversation {
    sample_rate: u32,
    frame_ms: u32,
    pcm: Vec<u8>,
    speech_ms: usize,
    silence_ms: usize,
    idle_ms: usize,
    speech_started: bool,
    utterance_id: u64,
}

async fn serve_voice_socket(mut socket: WebSocket, state: AppState, principal: Principal) {
    let policy = state.config.tools.realtime_voice.clone();
    // Enforce a time cap independent of a custom sample rate. This preserves the browser's
    // 60-second capture ceiling and prevents an 8 kHz setting from doubling the allowed time.
    let max_utterance_bytes = policy
        .max_utterance_bytes
        .min(policy.sample_rate as usize * 2 * 60);
    let stt_available =
        state.config.tools.stt && endpoint_is_http(state.config.tools.stt_endpoint.as_deref());
    let tts_available =
        state.config.tools.tts && endpoint_is_http(state.config.tools.tts_endpoint.as_deref());
    let report = capabilities_report(&state, stt_available, tts_available);
    if send_json(&mut socket, report).await.is_err() {
        return;
    }

    let mut conversation: Option<Conversation> = None;
    let mut state_name = "idle";
    while let Some(frame) = socket.next().await {
        let message = match frame {
            Ok(Message::Text(text)) if text.len() <= policy.max_message_bytes => {
                match serde_json::from_str::<Value>(text.as_str()) {
                    Ok(Value::Object(message)) => Value::Object(message),
                    _ => {
                        if send_json(&mut socket, json!({"type":"error","message":"invalid JSON message; expected an object with a 'type'"})).await.is_err() { break; }
                        continue;
                    }
                }
            }
            Ok(Message::Text(_)) => {
                if send_json(&mut socket, json!({"type":"error","message":"voice message exceeds configured max_message_bytes"})).await.is_err() { break; }
                continue;
            }
            Ok(Message::Ping(payload)) => {
                if socket.send(Message::Pong(payload)).await.is_err() {
                    break;
                }
                continue;
            }
            Ok(Message::Pong(_)) => continue,
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(Message::Binary(_)) => {
                if send_json(&mut socket, json!({"type":"error","message":"binary frames are unsupported; send base64 PCM16 JSON messages"})).await.is_err() { break; }
                continue;
            }
        };
        let kind = message
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "ping" => {
                if send_json(&mut socket, json!({"type":"status","state":state_name,"event":"pong"})).await.is_err() { break; }
            }
            "conversation_start" => {
                if conversation.is_some() {
                    if send_json(&mut socket, json!({"type":"error","message":"conversation is already active"})).await.is_err() { break; }
                    continue;
                }
                if !stt_available {
                    if send_json(&mut socket, json!({"type":"engine","capability":"stt","status":"not_configured","detail":"configure tools.stt=true and tools.stt_endpoint to enable voice transcription"})).await.is_err() { break; }
                    continue;
                }
                let format_ok = message.get("format").and_then(Value::as_str).is_none_or(|format| format == "pcm16");
                let channels_ok = message.get("channels").and_then(Value::as_u64).is_none_or(|channels| channels == 1);
                let rate_ok = message.get("sample_rate").and_then(Value::as_u64).is_none_or(|rate| rate == policy.sample_rate as u64);
                let frame_ok = message.get("frame_ms").and_then(Value::as_u64).is_none_or(|ms| ms == policy.frame_ms as u64);
                if !(format_ok && channels_ok && rate_ok && frame_ok) {
                    if send_json(&mut socket, json!({"type":"error","message":"conversation requires mono PCM16 at the advertised sample_rate and frame_ms"})).await.is_err() { break; }
                    continue;
                }
                conversation = Some(Conversation {
                    sample_rate: policy.sample_rate,
                    frame_ms: policy.frame_ms,
                    ..Conversation::default()
                });
                state_name = "listening";
                if send_json(&mut socket, json!({"type":"status","state":"listening","event":"started","sample_rate":policy.sample_rate,"frame_ms":policy.frame_ms})).await.is_err() { break; }
            }
            "conversation_stop" => {
                conversation = None;
                state_name = "idle";
                if send_json(&mut socket, json!({"type":"status","state":"idle","event":"stopped"})).await.is_err() { break; }
            }
            "arm" => {
                if send_json(&mut socket, json!({"type":"engine","capability":"wake_word","status":"not_configured","detail":"Phoenix has no wake-word recognition engine configured; push-to-talk and configured STT remain available"})).await.is_err() { break; }
            }
            "disarm" => {
                state_name = "idle";
                if send_json(&mut socket, json!({"type":"status","state":"idle","event":"disarmed"})).await.is_err() { break; }
            }
            "audio" => {
                let Some(active) = conversation.as_mut() else {
                    if send_json(&mut socket, json!({"type":"error","message":"audio frames ignored: conversation is not active (send conversation_start first)"})).await.is_err() { break; }
                    continue;
                };
                let Some(encoded) = message.get("data").and_then(Value::as_str) else {
                    if send_json(&mut socket, json!({"type":"error","message":"audio data must be base64 PCM16"})).await.is_err() { break; }
                    continue;
                };
                let frame_limit = active.sample_rate as usize * 2 * active.frame_ms as usize / 1000 * 4;
                let decoded = match decode_pcm(encoded, frame_limit) {
                    Ok(bytes) if bytes.len() % 2 == 0 => bytes,
                    Ok(_) => {
                        if send_json(&mut socket, json!({"type":"error","message":"PCM16 payload must contain complete 16-bit samples"})).await.is_err() { break; }
                        continue;
                    }
                    Err(error) => {
                        if send_json(&mut socket, json!({"type":"error","message":error})).await.is_err() { break; }
                        continue;
                    }
                };
                if active.pcm.len().saturating_add(decoded.len()) > max_utterance_bytes {
                    active.pcm.clear();
                    active.speech_ms = 0;
                    active.silence_ms = 0;
                    active.idle_ms = 0;
                    active.speech_started = false;
                    if send_json(&mut socket, json!({"type":"error","message":"voice utterance exceeded configured max_utterance_bytes and was discarded"})).await.is_err() { break; }
                    continue;
                }
                let frame_duration_ms = ((decoded.len() / 2 * 1000) / active.sample_rate as usize).max(1);
                let voiced = pcm_rms(&decoded) >= policy.energy_threshold;
                if voiced {
                    if !active.speech_started {
                        active.speech_started = true;
                        active.utterance_id = active.utterance_id.saturating_add(1);
                        if send_json(&mut socket, json!({"type":"status","state":"listening","event":"speech_started","utterance_id":active.utterance_id,"duration_ms":0})).await.is_err() { break; }
                    }
                    active.speech_ms = active.speech_ms.saturating_add(frame_duration_ms);
                    active.silence_ms = 0;
                    active.idle_ms = 0;
                } else if active.speech_started {
                    active.silence_ms = active.silence_ms.saturating_add(frame_duration_ms);
                } else {
                    active.idle_ms = active.idle_ms.saturating_add(frame_duration_ms);
                    let preroll_limit = active.sample_rate as usize * 2 * policy.pre_roll_ms as usize / 1000;
                    if active.pcm.len().saturating_add(decoded.len()) > preroll_limit {
                        active.pcm.clear();
                    }
                }
                active.pcm.extend_from_slice(&decoded);
                let finish = active.speech_started
                    && active.speech_ms >= policy.min_speech_ms as usize
                    && active.silence_ms >= policy.endpoint_silence_ms as usize;
                let discard_short = active.speech_started
                    && active.speech_ms < policy.min_speech_ms as usize
                    && active.silence_ms >= policy.endpoint_silence_ms as usize;
                if discard_short {
                    active.pcm.clear();
                    active.speech_ms = 0;
                    active.silence_ms = 0;
                    active.idle_ms = 0;
                    active.speech_started = false;
                }
                let discard_idle = !active.speech_started && active.idle_ms >= policy.idle_reset_ms as usize;
                if discard_idle {
                    active.pcm.clear();
                    active.idle_ms = 0;
                }
                if finish {
                    let pcm = std::mem::take(&mut active.pcm);
                    let sample_rate = active.sample_rate;
                    let speech_ms = active.speech_ms;
                    let utterance_id = active.utterance_id;
                    active.speech_ms = 0;
                    active.silence_ms = 0;
                    active.idle_ms = 0;
                    active.speech_started = false;
                    state_name = "processing";
                    if send_json(&mut socket, json!({"type":"status","state":"processing","event":"processing","utterance_id":utterance_id})).await.is_err() { break; }
                    let result = transcribe_pcm(&state, sample_rate, &pcm).await;
                    match result {
                        Ok((text, engine)) => {
                            if send_json(&mut socket, json!({"type":"transcript","text":text,"language":Value::Null,"engine":engine,"tier":"T1","final":true,"utterance_id":utterance_id,"duration_ms":speech_ms,"reason":"silence"})).await.is_err() { break; }
                        }
                        Err(error) => {
                            tracing::warn!(%error, "configured realtime STT provider failed");
                            if send_json(&mut socket, json!({"type":"engine","capability":"stt","status":"failed","detail":"the configured transcription provider did not produce a transcript","final":true,"utterance_id":utterance_id})).await.is_err() { break; }
                        }
                    }
                    state_name = "listening";
                }
            }
            "transcribe" => {
                if !stt_available {
                    if send_json(&mut socket, json!({"type":"engine","capability":"stt","status":"not_configured","detail":"configure tools.stt=true and tools.stt_endpoint to enable transcription"})).await.is_err() { break; }
                    continue;
                }
                let Some(encoded) = message.get("data").and_then(Value::as_str) else {
                    if send_json(&mut socket, json!({"type":"error","message":"transcribe data must be base64 PCM16"})).await.is_err() { break; }
                    continue;
                };
                let decoded_limit = max_utterance_bytes.min(policy.max_message_bytes.saturating_mul(3) / 4);
                let pcm = match decode_pcm(encoded, decoded_limit) {
                    Ok(bytes) if !bytes.is_empty() && bytes.len() % 2 == 0 => bytes,
                    Ok(_) => {
                        if send_json(&mut socket, json!({"type":"error","message":"transcribe payload must contain non-empty PCM16 samples"})).await.is_err() { break; }
                        continue;
                    }
                    Err(error) => {
                        if send_json(&mut socket, json!({"type":"error","message":error})).await.is_err() { break; }
                        continue;
                    }
                };
                let sample_rate = message.get("sample_rate").and_then(Value::as_u64).unwrap_or(policy.sample_rate as u64) as u32;
                if sample_rate != policy.sample_rate {
                    if send_json(&mut socket, json!({"type":"error","message":"transcribe sample_rate must match the advertised rate"})).await.is_err() { break; }
                    continue;
                }
                let previous_state = state_name;
                state_name = "processing";
                if send_json(&mut socket, json!({"type":"status","state":"processing","event":"processing"})).await.is_err() { break; }
                match transcribe_pcm(&state, sample_rate, &pcm).await {
                    Ok((text, engine)) => {
                        if send_json(&mut socket, json!({"type":"transcript","text":text,"language":Value::Null,"engine":engine,"tier":"T1","final":true})).await.is_err() { break; }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "configured realtime STT provider failed");
                        if send_json(&mut socket, json!({"type":"engine","capability":"stt","status":"failed","detail":"the configured transcription provider did not produce a transcript","final":true})).await.is_err() { break; }
                    }
                }
                state_name = previous_state;
            }
            _ => {
                if send_json(&mut socket, json!({"type":"error","message":format!("unknown message type {kind:?}; expected arm|disarm|audio|transcribe|conversation_start|conversation_stop|ping")})).await.is_err() { break; }
            }
        }
    }
    tracing::debug!(principal_id = %principal.id, "realtime voice socket closed");
}

fn capabilities_report(state: &AppState, stt: bool, tts: bool) -> Value {
    let policy = &state.config.tools.realtime_voice;
    let max_utterance_bytes = policy
        .max_utterance_bytes
        .min(policy.sample_rate as usize * 2 * 60);
    let stt_row = json!({"kind":"stt","capability":"stt","tier":"T1","engine":"phoenix_openai_compatible","status":if stt {"available"} else {"not_configured"},"requests":true,"executor":if stt {"configured_endpoint"} else {"unconfigured"}});
    let tts_row = json!({"kind":"tts","capability":"tts","tier":"T1","engine":"phoenix_openai_compatible","status":if tts {"available"} else {"not_configured"},"requests":true,"executor":if tts {"configured_endpoint"} else {"unconfigured"}});
    let wake_row = json!({"kind":"wake_word","capability":"wake_word","tier":"T3","engine":"unconfigured","status":"not_configured","requests":false,"executor":"unconfigured","detail":"No wake-word recognition engine is configured."});
    let voice = json!({"kind":"voice","capability":"voice","tier":"T3","engine":"phoenix_pcm_energy_endpointing","status":if stt {"available"} else {"not_configured"},"requests":true,"executor":if stt {"configured_stt_endpoint"} else {"unconfigured"},"enabled":stt || tts,"tts":{"autoplay":null,"voice":state.config.tools.tts_voice},"stt":{"model_size":state.config.tools.stt_model,"language":null},"wake_word":{"engine":"unconfigured"},"streaming":{"sample_rate":policy.sample_rate,"frame_ms":policy.frame_ms,"max_frame_bytes":policy.max_message_bytes.min(256 * 1024),"max_utterance_seconds":max_utterance_bytes / (policy.sample_rate as usize * 2)},"detail":"Voice status reflects configuration. Hands-free segmentation uses bounded PCM energy endpointing; wake-word recognition is not configured."});
    json!({"rows":[stt_row,tts_row,wake_row,voice.clone()],"stt":stt_row,"tts":tts_row,"wake_word":wake_row,"voice":voice,"note":"Phoenix reports configured providers without making an outbound probe."})
}

fn endpoint_is_http(endpoint: Option<&str>) -> bool {
    endpoint
        .and_then(|value| url::Url::parse(value).ok())
        .is_some_and(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
}

fn decode_pcm(encoded: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let max_encoded = max_bytes.saturating_add(2) / 3 * 4;
    if encoded.is_empty() || encoded.len() > max_encoded {
        return Err("encoded PCM payload is empty or exceeds its configured byte limit".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| "PCM payload is not valid base64".to_owned())?;
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err("decoded PCM payload is empty or exceeds its configured byte limit".into());
    }
    Ok(bytes)
}

fn pcm_rms(pcm: &[u8]) -> u32 {
    let mut samples = pcm
        .chunks_exact(2)
        .map(|sample| i16::from_le_bytes([sample[0], sample[1]]) as i64);
    let mut squares = 0_u128;
    let mut count = 0_u128;
    for sample in &mut samples {
        squares += (sample * sample) as u128;
        count += 1;
    }
    if count == 0 {
        return 0;
    }
    ((squares / count) as f64).sqrt().round() as u32
}

fn pcm_wav(sample_rate: u32, pcm: &[u8]) -> Result<Vec<u8>, String> {
    if pcm.is_empty() || pcm.len() % 2 != 0 {
        return Err("PCM16 audio must be non-empty and contain complete samples".into());
    }
    let data_len = u32::try_from(pcm.len()).map_err(|_| "PCM audio is too large".to_owned())?;
    let riff_len = data_len
        .checked_add(36)
        .ok_or_else(|| "PCM WAV is too large".to_owned())?;
    let mut wav = Vec::with_capacity(pcm.len() + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_len.to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(pcm);
    Ok(wav)
}

async fn transcribe_pcm(
    state: &AppState,
    sample_rate: u32,
    pcm: &[u8],
) -> Result<(String, &'static str), String> {
    if !state.config.tools.stt || !endpoint_is_http(state.config.tools.stt_endpoint.as_deref()) {
        return Err(
            "speech-to-text is not configured; set tools.stt=true and tools.stt_endpoint".into(),
        );
    }
    let wav = pcm_wav(sample_rate, pcm)?;
    let config = phoenix_tools::audio::AudioConfig {
        stt_endpoint: state.config.tools.stt_endpoint.clone(),
        stt_model: state.config.tools.stt_model.clone(),
        stt_api_key: state
            .config
            .tools
            .stt_api_key
            .as_ref()
            .filter(|secret| !secret.is_empty())
            .map(|secret| secret.expose().to_owned()),
        ..phoenix_tools::audio::AudioConfig::default()
    };
    let transcript =
        phoenix_tools::audio::transcribe(&config, "voice.wav", "audio/wav", &wav, None, None)
            .await?;
    Ok((transcript, "phoenix_openai_compatible"))
}

async fn send_json(socket: &mut WebSocket, value: Value) -> Result<(), axum::Error> {
    socket.send(Message::Text(value.to_string().into())).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_wav_has_correct_mono_pcm16_header() {
        let wav = pcm_wav(16_000, &[0, 0, 1, 0]).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 16);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 4);
    }

    #[test]
    fn energy_detector_uses_pcm16_amplitude_without_overflow() {
        assert_eq!(pcm_rms(&[0, 0, 0, 0]), 0);
        assert_eq!(pcm_rms(&[0xff, 0x7f, 0x01, 0x80]), 32_767);
    }

    #[test]
    fn malformed_pcm_is_rejected_before_provider_calls() {
        assert!(pcm_wav(16_000, &[]).is_err());
        assert!(pcm_wav(16_000, &[1]).is_err());
        assert!(decode_pcm("not base64", 128).is_err());
    }
}
