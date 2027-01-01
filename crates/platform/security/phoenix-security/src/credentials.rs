//! Channel-credential envelope encryption and decryption. The security crate
//! owns every AES-256-GCM credential path.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use serde_json::Value;

fn channel_cipher(operation: &str) -> Result<Aes256Gcm, String> {
    let key = std::env::var("PHOENIX_CREDENTIAL_KEY").map_err(|_| {
        format!("PHOENIX_CREDENTIAL_KEY is required to {operation} channel credentials")
    })?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .map_err(|_| {
            "PHOENIX_CREDENTIAL_KEY must be base64-encoded 32-byte key material".to_owned()
        })?;
    let key: [u8; 32] = key
        .try_into()
        .map_err(|_| "PHOENIX_CREDENTIAL_KEY must decode to exactly 32 bytes".to_owned())?;
    Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "could not initialize the credential encryption key".to_owned())
}

/// Encrypt a channel credential for `owner_id`, `provider` and `field`.
///
/// # Errors
///
/// Returns a message when key material is missing or invalid, or encryption
/// fails.
pub fn encrypt_channel_secret(
    secret: &str,
    owner_id: &str,
    provider: &str,
    field: &str,
) -> Result<Value, String> {
    let cipher = channel_cipher("save")?;
    let nonce = *uuid::Uuid::new_v4().as_bytes();
    encrypt_with_cipher(&cipher, secret, owner_id, provider, field, &nonce[..12])
}

fn encrypt_with_cipher(
    cipher: &Aes256Gcm,
    secret: &str,
    owner_id: &str,
    provider: &str,
    field: &str,
    nonce_bytes: &[u8],
) -> Result<Value, String> {
    let nonce = Nonce::try_from(nonce_bytes)
        .map_err(|_| "channel credential nonce has an invalid length".to_owned())?;
    let aad = format!("phoenix-channel-credential:v1:{owner_id}:{provider}:{field}");
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: secret.as_bytes(),
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| "channel credential encryption failed".to_owned())?;
    Ok(serde_json::json!({
        "algorithm": "aes-256-gcm",
        "aad_version": 1,
        "nonce": base64::engine::general_purpose::STANDARD.encode(nonce_bytes),
        "ciphertext": base64::engine::general_purpose::STANDARD.encode(ciphertext),
    }))
}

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
    let cipher = channel_cipher("use")?;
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

#[cfg(test)]
mod tests {
    use super::{encrypt_with_cipher, Aes256Gcm, Nonce, Payload};
    use aes_gcm::aead::{Aead, KeyInit};
    use base64::Engine as _;

    #[test]
    fn encrypted_channel_secret_round_trips_with_its_context(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let cipher = Aes256Gcm::new_from_slice(&[7; 32])?;
        let nonce_bytes = [3; 12];
        let envelope = encrypt_with_cipher(
            &cipher,
            "service-secret",
            "owner-42",
            "telegram",
            "token",
            &nonce_bytes,
        )?;

        assert_eq!(envelope["algorithm"], "aes-256-gcm");
        assert_eq!(envelope["aad_version"], 1);
        let encoded_nonce = envelope["nonce"]
            .as_str()
            .ok_or("encrypted channel credential omitted its nonce")?;
        let nonce_bytes = base64::engine::general_purpose::STANDARD.decode(encoded_nonce)?;
        let nonce = Nonce::try_from(nonce_bytes.as_slice())?;
        let encoded_ciphertext = envelope["ciphertext"]
            .as_str()
            .ok_or("encrypted channel credential omitted its ciphertext")?;
        let ciphertext = base64::engine::general_purpose::STANDARD.decode(encoded_ciphertext)?;
        let plaintext = cipher.decrypt(
            &nonce,
            Payload {
                msg: &ciphertext,
                aad: b"phoenix-channel-credential:v1:owner-42:telegram:token",
            },
        )?;

        assert_eq!(plaintext, b"service-secret");
        assert!(cipher
            .decrypt(
                &nonce,
                Payload {
                    msg: &ciphertext,
                    aad: b"phoenix-channel-credential:v1:owner-42:discord:token",
                },
            )
            .is_err());
        Ok(())
    }
}
