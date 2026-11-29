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
// Canonical implementation lives in phoenix-security::credentials; the
// former copies were byte-identical and moved verbatim. The module path is
// preserved so every call site is unchanged.
pub use phoenix_security::credentials::decrypt_channel_secret;

// Canonical implementation lives in phoenix-api-kernel::model_support; the
// former copies were byte-identical and moved verbatim. The module path is
// preserved so every call site is unchanged.
pub use phoenix_api_kernel::model_support::{
    consolidation_service, memory_plugin_service, model_detector,
};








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




