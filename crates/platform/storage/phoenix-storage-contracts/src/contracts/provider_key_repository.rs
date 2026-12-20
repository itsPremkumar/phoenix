//! Provider API key storage contract.
//!
//! Provider keys are secrets: the value is write-only from a client's point of
//! view. It enters through [`ProviderKeyRepository::set_provider_key`], is only
//! ever resolved for a provider call through
//! [`ProviderKeyRepository::get_provider_key`], and every list/read surface
//! returns [`ProviderKeyMetadata`] - identity, timestamps and non-reversible
//! hints - never the value. Implementations must not log, error-format or
//! echo key material on any path.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use phoenix_security::secret_source::Secret;
use sha2::{Digest, Sha256};

use crate::records::provider_key::ProviderKeyMetadata;

/// Longest accepted key name, in bytes.
pub const PROVIDER_KEY_NAME_MAX_BYTES: usize = 128;

/// Longest accepted key value, in bytes. Real provider keys are far shorter;
/// the bound keeps a hostile body from writing an unbounded secret.
pub const PROVIDER_KEY_MAX_BYTES: usize = 8 * 1024;

/// Shortest secret for which the last four characters are shown. Below this,
/// revealing a tail would reveal most of the key, so it is fully masked.
pub const PROVIDER_KEY_LAST4_MIN_CHARS: usize = 8;

/// Owner-scoped store of provider API keys keyed by
/// `(owner, provider, key name)`.
///
/// `owner_id` is the owner scope of the authenticated principal. Implementations
/// filter by it exactly and never widen it; callers pass the scope they are
/// authorized for, never a client-supplied value.
#[async_trait]
pub trait ProviderKeyRepository: Send + Sync {
    /// Store (insert or replace) one key and return its metadata.
    ///
    /// The returned metadata never carries the value. Replacing an existing
    /// `(owner, provider, name)` keeps its `created_at` and refreshes
    /// `updated_at`.
    async fn set_provider_key(
        &self,
        owner_id: &str,
        provider: &str,
        name: &str,
        secret: &Secret,
    ) -> Result<ProviderKeyMetadata>;

    /// Resolve one stored key for a provider call.
    ///
    /// This is the only operation that yields key material; it must never be
    /// wired to an HTTP response or logged. `None` means no such key.
    async fn get_provider_key(
        &self,
        owner_id: &str,
        provider: &str,
        name: &str,
    ) -> Result<Option<Secret>>;

    /// Metadata for every key of one provider, ordered by name. Never values.
    async fn list_provider_keys(
        &self,
        owner_id: &str,
        provider: &str,
    ) -> Result<Vec<ProviderKeyMetadata>>;

    /// Remove one key; `true` when a row was removed, `false` when absent.
    async fn delete_provider_key(
        &self,
        owner_id: &str,
        provider: &str,
        name: &str,
    ) -> Result<bool>;

    /// Whether one key exists, without resolving its value.
    async fn has_provider_key(&self, owner_id: &str, provider: &str, name: &str) -> Result<bool> {
        Ok(self
            .get_provider_key(owner_id, provider, name)
            .await?
            .is_some())
    }
}

/// Hex SHA-256 of a secret. Safe to display: it identifies a key without
/// revealing it.
pub fn provider_key_fingerprint(secret: &str) -> String {
    let digest = Sha256::digest(secret.as_bytes());
    hex::encode(digest)
}

/// Deterministic key name derived from the secret: adding the same secret
/// twice updates one row instead of duplicating it.
pub fn provider_key_name(secret: &str) -> String {
    let fingerprint = provider_key_fingerprint(secret);
    let prefix: String = fingerprint.chars().take(16).collect();
    format!("key-{prefix}")
}

/// Last four characters of a secret, or `****` when it is too short to show a
/// tail safely.
pub fn provider_key_last4(secret: &str) -> String {
    let count = secret.chars().count();
    if count < PROVIDER_KEY_LAST4_MIN_CHARS {
        return "****".to_string();
    }
    secret.chars().skip(count - 4).collect()
}

/// Validate a provider id used on a provider-key operation.
pub fn validate_provider_key_provider(provider: &str) -> Result<()> {
    if provider.trim().is_empty() {
        return Err(PhoenixError::Invalid(
            "provider must not be empty".to_string(),
        ));
    }
    if provider.len() > PROVIDER_KEY_NAME_MAX_BYTES {
        return Err(PhoenixError::Invalid(format!(
            "provider must be at most {PROVIDER_KEY_NAME_MAX_BYTES} bytes"
        )));
    }
    if provider.chars().any(char::is_control) {
        return Err(PhoenixError::Invalid(
            "provider must not contain control characters".to_string(),
        ));
    }
    Ok(())
}

/// Validate a key name used on a provider-key operation.
pub fn validate_provider_key_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(PhoenixError::Invalid(
            "provider key name must not be empty".to_string(),
        ));
    }
    if name.len() > PROVIDER_KEY_NAME_MAX_BYTES {
        return Err(PhoenixError::Invalid(format!(
            "provider key name must be at most {PROVIDER_KEY_NAME_MAX_BYTES} bytes"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(PhoenixError::Invalid(
            "provider key name must not contain control characters".to_string(),
        ));
    }
    Ok(())
}

/// Validate a submitted secret before it is stored. The error never repeats
/// the value.
pub fn validate_provider_key_secret(secret: &str) -> Result<()> {
    if secret.trim().is_empty() {
        return Err(PhoenixError::Invalid(
            "provider key must not be empty".to_string(),
        ));
    }
    if secret.len() > PROVIDER_KEY_MAX_BYTES {
        return Err(PhoenixError::Invalid(format!(
            "provider key must be at most {PROVIDER_KEY_MAX_BYTES} bytes"
        )));
    }
    if secret.chars().any(char::is_control) {
        return Err(PhoenixError::Invalid(
            "provider key must not contain control characters".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_hints_never_reveal_a_short_secret() {
        assert_eq!(provider_key_last4("short"), "****");
        assert_eq!(provider_key_last4("12345678"), "5678");
        assert_eq!(provider_key_last4("sk-live-abcdef-9876"), "9876");
    }

    #[test]
    fn the_name_is_stable_and_derived_from_the_secret() {
        let first = provider_key_name("sk-live-abcdef-9876");
        assert_eq!(first, provider_key_name("sk-live-abcdef-9876"));
        assert_ne!(first, provider_key_name("sk-live-abcdef-9877"));
        assert!(first.starts_with("key-"));
        assert_eq!(first.len(), 4 + 16);
        assert!(!first.contains("sk-live"));
    }

    #[test]
    fn validation_rejects_bad_input_without_repeating_the_secret() {
        assert!(validate_provider_key_secret("").is_err());
        assert!(validate_provider_key_secret("   ").is_err());
        assert!(validate_provider_key_secret("sk-\n-live").is_err());
        let too_long = "x".repeat(PROVIDER_KEY_MAX_BYTES + 1);
        let error = validate_provider_key_secret(&too_long).unwrap_err();
        assert!(!error.to_string().contains(&too_long));
        assert!(validate_provider_key_provider("").is_err());
        assert!(validate_provider_key_name("").is_err());
    }
}
