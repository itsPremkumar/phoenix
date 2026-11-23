//! Compatibility helpers used by the extracted execution family.
//! They used to be private helpers of other route families in phoenix-api.

#![allow(dead_code)]

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::http::StatusCode;
use axum::response::Response;
use base64::Engine as _;
use phoenix_api_kernel::api_error_json as api_error;
use phoenix_api_kernel::AppState;
use serde_json::{json, Value};

pub fn consolidation_service(
    state: &AppState,
) -> Result<phoenix_memory::ConsolidationService, Response> {
    let service = memory_plugin_service(
        state,
        phoenix_memory::MemoryPlugin::CONSOLIDATION_PLUGIN,
        || phoenix_memory::ConsolidationService::new(state.memory.clone()),
    )?;
    let service = service
        .as_ref()
        .clone()
        .with_policy(phoenix_memory::ConsolidationPolicy {
            max_items_per_type: state.config.memory.max_items_per_type,
            ..phoenix_memory::ConsolidationPolicy::default()
        });
    if !state.config.memory.model_conflict_detection {
        return Ok(service);
    }
    match model_detector(state) {
        Some(detector) => Ok(service.with_detector(detector)),
        None => Ok(service),
    }
}

fn model_detector(
    state: &AppState,
) -> Option<std::sync::Arc<phoenix_memory::ModelConflictDetector>> {
    let model = state.config.default_model.clone()?;
    Some(std::sync::Arc::new(
        phoenix_memory::ModelConflictDetector::new(
            std::sync::Arc::new(state.models.clone()),
            model,
        ),
    ))
}

fn memory_plugin_service<T>(
    state: &AppState,
    plugin_id: &'static str,
    compatibility: impl FnOnce() -> T,
) -> Result<std::sync::Arc<T>, Response>
where
    T: phoenix_memory::MemoryServiceBinding,
{
    let prototype = if let Some(status) = state
        .plugin_statuses
        .iter()
        .find(|status| status.id == plugin_id)
    {
        if status.state != phoenix_plugins::PluginState::Active {
            return Err(api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("memory plugin `{plugin_id}` is not active"),
            ));
        }
        state.tools.runtime_service::<T>().ok_or_else(|| {
            api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                &format!("memory plugin `{plugin_id}` did not publish its required service"),
            )
        })?
    } else if state.plugin_statuses.is_empty() {
        std::sync::Arc::new(compatibility())
    } else {
        return Err(api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("memory plugin `{plugin_id}` is not part of the active composition"),
        ));
    };
    Ok(std::sync::Arc::new(
        prototype.bind_memory(state.memory.clone()),
    ))
}


pub fn encrypt_channel_secret(
    secret: &str,
    owner_id: &str,
    provider: &str,
    field: &str,
) -> Result<Value, String> {
    let key = std::env::var("PHOENIX_CREDENTIAL_KEY")
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY is required to save channel credentials".to_owned())?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .map_err(|_| {
            "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".to_owned()
        })?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY must decode to exactly 32 bytes".to_owned())?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "could not initialize the credential encryption key".to_owned())?;
    let nonce = *uuid::Uuid::new_v4().as_bytes();
    let aad = format!("phoenix-channel-credential:v1:{owner_id}:{provider}:{field}");
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce[..12]),
            Payload {
                msg: secret.as_bytes(),
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "channel credential encryption failed".to_owned())?;
    Ok(json!({
        "algorithm": "aes-256-gcm",
        "aad_version": 1,
        "nonce": base64::engine::general_purpose::STANDARD.encode(&nonce[..12]),
        "ciphertext": base64::engine::general_purpose::STANDARD.encode(ciphertext),
    }))
}

pub fn decrypt_channel_secret(
    envelope: &Value,
    owner_id: &str,
    provider: &str,
    field: &str,
) -> Result<String, String> {
    if envelope.get("algorithm").and_then(Value::as_str) != Some("aes-256-gcm")
        || envelope.get("aad_version").and_then(Value::as_u64) != Some(1)
    {
        return Err("unsupported encrypted channel credential envelope".to_owned());
    }
    let key = std::env::var("PHOENIX_CREDENTIAL_KEY")
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY is required to use channel credentials".to_owned())?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .map_err(|_| {
            "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".to_owned()
        })?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY must decode to exactly 32 bytes".to_owned())?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "could not initialize the credential encryption key".to_owned())?;
    let nonce = envelope
        .get("nonce")
        .and_then(Value::as_str)
        .ok_or_else(|| "encrypted channel credential is missing its nonce".to_owned())?;
    let nonce = base64::engine::general_purpose::STANDARD
        .decode(nonce)
        .map_err(|_| "encrypted channel credential has an invalid nonce".to_owned())?;
    let nonce: [u8; 12] = nonce
        .try_into()
        .map_err(|_| "encrypted channel credential nonce has an invalid length".to_owned())?;
    let ciphertext = envelope
        .get("ciphertext")
        .and_then(Value::as_str)
        .ok_or_else(|| "encrypted channel credential is missing its ciphertext".to_owned())?;
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(ciphertext)
        .map_err(|_| "encrypted channel credential has invalid ciphertext encoding".to_owned())?;
    let aad = format!("phoenix-channel-credential:v1:{owner_id}:{provider}:{field}");
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &ciphertext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "channel credential authentication failed".to_owned())?;
    String::from_utf8(plaintext)
        .map_err(|_| "decrypted channel credential is not valid UTF-8".to_owned())
}


