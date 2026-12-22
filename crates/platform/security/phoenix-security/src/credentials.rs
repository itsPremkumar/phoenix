//! Channel-credential envelope decryption. Canonical home: the security
//! crate owns every AES-256-GCM credential path; the former copies in
//! phoenix-api-execution and phoenix-api-parity-rest were byte-identical.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use serde_json::Value;

/// Decrypt a channel credential envelope for `owner_id`, `provider` and
/// `field`.
///
/// # Errors
///
/// Returns a message when the envelope is unsupported, the key material is
/// missing or invalid, or decryption fails.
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
    let nonce = Nonce::try_from(&nonce[..])
        .map_err(|_| "encrypted channel credential nonce has an invalid length".to_owned())?;
    let plaintext = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &ciphertext,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "channel credential authentication failed".to_owned())?;
    String::from_utf8(plaintext)
        .map_err(|_| "decrypted channel credential is not valid UTF-8".to_owned())
}
