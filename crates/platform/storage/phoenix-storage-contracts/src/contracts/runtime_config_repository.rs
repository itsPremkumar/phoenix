use crate::{RuntimeConfigAuditRow, RuntimeConfigRow};
use async_trait::async_trait;
use phoenix_core::Result;

/// Replacement written over secret-like values by [`redact_secrets_in_value`].
pub const REDACTED_SECRET: &str = "[REDACTED]";

/// Owner-scoped runtime-configuration store with an append-only audit trail.
///
/// `scope` is the owner scope of the authenticated principal. Implementations
/// filter by it exactly and never widen it; callers must pass the scope they
/// are authorized for instead of a client-supplied value.
///
/// Stored values are configuration, not secrets. Secret material (provider
/// keys, tokens, passwords) belongs in the secret store; callers that accept
/// arbitrary JSON must run [`redact_secrets_in_value`] before
/// [`RuntimeConfigRepository::put_runtime_config`].
#[async_trait]
pub trait RuntimeConfigRepository: Send + Sync {
    /// Every stored section for one scope, ordered by section name.
    async fn list_runtime_config(&self, scope: &str) -> Result<Vec<RuntimeConfigRow>>;

    /// One stored section, or `None` when the scope never wrote it.
    async fn get_runtime_config(
        &self,
        scope: &str,
        section: &str,
    ) -> Result<Option<RuntimeConfigRow>>;

    /// Store one section and append its audit entry atomically.
    ///
    /// `value` must be a JSON object (the stored schema is a flexible object).
    /// `expected_version` is the optimistic-concurrency token the caller last
    /// read; a stale token is rejected with `PhoenixError::Conflict` and
    /// writes neither the row nor an audit entry. `None` skips the caller check
    /// but still increments the stored version. The audit entry records the
    /// previous and new versions plus a value-free diff summary.
    async fn put_runtime_config(
        &self,
        scope: &str,
        section: &str,
        value: &serde_json::Value,
        expected_version: Option<i64>,
        source: &str,
        actor: &str,
    ) -> Result<RuntimeConfigRow>;

    /// Append one audit entry. Entries are immutable once written.
    async fn append_config_audit(&self, entry: &RuntimeConfigAuditRow) -> Result<()>;

    /// The newest audit entries for one scope, newest first, bounded by
    /// `limit`.
    async fn list_config_audit(
        &self,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<RuntimeConfigAuditRow>>;
}

/// Recursively replace secret-like values in a JSON document with
/// [`REDACTED_SECRET`].
///
/// Keys are matched case-insensitively after splitting camelCase and
/// normalizing `-` to `_` into components (the same rule the frontend's
/// `isSecretFieldName` implements):
///
/// - `secret`, `password`, `passwd`, `credential(s)`, `authorization`,
///   `bearer` or `apikey` as a component marks a credential anywhere;
/// - `token` marks a credential only as the LAST component (`token`,
///   `access_token`, `refresh_token`) - `max_tokens`, `token_budget`,
///   `tokenizer` and `token_count` are measurements, not credentials;
/// - `key` marks a credential when it is the whole name or paired with `api`,
///   `private`, `access`, `signing`, `encryption`, `master` or `auth`
///   (`api_key`, `private-key`, `access_key`), while a benign `sort_key` is
///   not;
/// - a name whose last component is `env`, `id` or `name` is a reference to a
///   credential (`key_env`, `api_key_env`, `token_id`), not the credential.
///
/// Arrays and nested objects are walked; non-object values are returned
/// unchanged.
pub fn redact_secrets_in_value(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(object) => {
            let mut redacted = serde_json::Map::with_capacity(object.len());
            for (key, value) in object {
                let replacement = if is_secret_key(key) {
                    serde_json::Value::String(REDACTED_SECRET.to_string())
                } else {
                    redact_secrets_in_value(value)
                };
                redacted.insert(key.clone(), replacement);
            }
            serde_json::Value::Object(redacted)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(redact_secrets_in_value).collect())
        }
        other => other.clone(),
    }
}

/// Components that always name a credential, wherever they appear.
const SECRET_COMPONENTS: [&str; 8] = [
    "secret",
    "password",
    "passwd",
    "credential",
    "credentials",
    "authorization",
    "bearer",
    "apikey",
];

/// Components that qualify a `key`/`keys` component as a credential.
const KEY_QUALIFIERS: [&str; 7] = [
    "api",
    "private",
    "access",
    "signing",
    "encryption",
    "master",
    "auth",
];

/// Split a field name into lower-case components: camelCase becomes
/// `camel_case`, `-` becomes `_`, and empty segments are dropped.
fn field_components(key: &str) -> Vec<String> {
    let mut normalized = String::with_capacity(key.len() + 4);
    let mut previous: Option<char> = None;
    for character in key.chars() {
        if character == '-' {
            normalized.push('_');
        } else if character.is_ascii_uppercase() {
            if previous.is_some_and(|before| before != '_' && !before.is_ascii_uppercase()) {
                normalized.push('_');
            }
            normalized.push(character.to_ascii_lowercase());
        } else {
            normalized.push(character.to_ascii_lowercase());
        }
        previous = Some(character);
    }
    normalized
        .split('_')
        .filter(|component| !component.is_empty())
        .map(str::to_owned)
        .collect()
}

fn is_secret_key(key: &str) -> bool {
    let components = field_components(key);
    let Some(last) = components.last().map(String::as_str) else {
        return false;
    };
    // `key_env`, `api_key_id` and `token_name` point at a credential; they are
    // not the credential.
    if matches!(last, "env" | "id" | "name") {
        return false;
    }
    if components
        .iter()
        .any(|component| SECRET_COMPONENTS.contains(&component.as_str()))
    {
        return true;
    }
    if components
        .windows(2)
        .any(|pair| pair[0] == "api" && pair[1] == "key")
    {
        return true;
    }
    if last == "token" {
        return true;
    }
    if matches!(last, "key" | "keys")
        && components[..components.len() - 1]
            .iter()
            .any(|component| KEY_QUALIFIERS.contains(&component.as_str()))
    {
        return true;
    }
    components.len() == 1 && components[0] == "key"
}

/// Redact like [`redact_secrets_in_value`], but never destroy a value the
/// caller already shows as [`REDACTED_SECRET`]: a placeholder keeps what
/// `stored` holds at the same path, and is dropped when nothing is stored
/// there.
///
/// A read redacts, an editor writes the redacted document back, so treating
/// the placeholder as a value would overwrite the real secret with it.
pub fn redact_secrets_keeping_redacted(
    value: &serde_json::Value,
    stored: &serde_json::Value,
) -> serde_json::Value {
    redact_keeping(value, Some(stored)).unwrap_or(serde_json::Value::Null)
}

fn redact_keeping(
    value: &serde_json::Value,
    stored: Option<&serde_json::Value>,
) -> Option<serde_json::Value> {
    match value {
        serde_json::Value::String(text) if text == REDACTED_SECRET => {
            stored.filter(|stored| !stored.is_null()).cloned()
        }
        serde_json::Value::Object(object) => {
            let stored_object = stored.and_then(serde_json::Value::as_object);
            let mut redacted = serde_json::Map::with_capacity(object.len());
            for (key, entry) in object {
                let stored_entry = stored_object.and_then(|stored| stored.get(key));
                let replacement = if is_secret_key(key) {
                    match entry {
                        serde_json::Value::String(text) if text == REDACTED_SECRET => {
                            stored_entry.cloned()
                        }
                        _ => Some(serde_json::Value::String(REDACTED_SECRET.to_string())),
                    }
                } else {
                    redact_keeping(entry, stored_entry)
                };
                if let Some(replacement) = replacement {
                    redacted.insert(key.clone(), replacement);
                }
            }
            Some(serde_json::Value::Object(redacted))
        }
        serde_json::Value::Array(items) => {
            let stored_items = stored.and_then(serde_json::Value::as_array);
            Some(serde_json::Value::Array(
                items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| {
                        redact_keeping(item, stored_items.and_then(|stored| stored.get(index)))
                    })
                    .collect(),
            ))
        }
        other => Some(other.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secret_like_fields_are_redacted() {
        let value = json!({
            "model": "openai/gpt",
            "api_key": "sk-live-123",
            "token": "tok-live-456",
            "password": "hunter2",
            "nested": {"client_secret": "nested-secret", "retries": 3},
            "providers": [{"name": "primary", "access_token": "array-secret"}],
        });

        let redacted = redact_secrets_in_value(&value);

        assert_eq!(redacted["api_key"], REDACTED_SECRET);
        assert_eq!(redacted["token"], REDACTED_SECRET);
        assert_eq!(redacted["password"], REDACTED_SECRET);
        assert_eq!(redacted["nested"]["client_secret"], REDACTED_SECRET);
        assert_eq!(redacted["nested"]["retries"], 3);
        assert_eq!(redacted["providers"][0]["access_token"], REDACTED_SECRET);
        assert_eq!(redacted["providers"][0]["name"], "primary");
        assert_eq!(redacted["model"], "openai/gpt");

        let text = redacted.to_string();
        for secret in [
            "sk-live-123",
            "tok-live-456",
            "hunter2",
            "nested-secret",
            "array-secret",
        ] {
            assert!(!text.contains(secret), "`{secret}` survived redaction");
        }
    }

    #[test]
    fn non_secret_values_are_untouched() {
        let value = json!({
            "model": "m",
            "count": 2,
            "enabled": true,
            "sort_key": "priority",
            "items": [1, 2, 3],
            "empty": null,
        });
        assert_eq!(redact_secrets_in_value(&value), value);
        assert_eq!(redact_secrets_in_value(&json!("plain")), json!("plain"));
        assert_eq!(redact_secrets_in_value(&json!(null)), json!(null));
    }

    #[test]
    fn redaction_is_idempotent() {
        let once = redact_secrets_in_value(&json!({"api_key": "x", "nested": {"token": "y"}}));
        assert_eq!(redact_secrets_in_value(&once), once);
    }

    #[test]
    fn token_measurements_and_references_are_not_secrets() {
        // A key that merely mentions tokens is a measurement or a reference:
        // redacting it would destroy the stored configuration (max_tokens was
        // being persisted as `[REDACTED]`).
        let value = json!({
            "max_tokens": 4096,
            "max_output_tokens": 8192,
            "token_budget": 100_000,
            "tokenizer": "cl100k_base",
            "token_count": 42,
            "tokens_in": 10,
            "tokens_out": 20,
            "token_limit": 500,
            "token_expires_at": "2026-12-18T00:00:00Z",
            "api_key_env": "OPENAI_API_KEY",
            "key_env": "OPENAI_API_KEY",
            "key_id": "kid-1",
            "key_name": "primary",
        });
        assert_eq!(redact_secrets_in_value(&value), value);
    }

    #[test]
    fn a_redacted_placeholder_keeps_the_stored_value() {
        let stored = json!({"api_key": "sk-live", "max_tokens": 10, "nested": {"token": "tok"}});
        let submitted = json!({
            "api_key": REDACTED_SECRET,
            "max_tokens": 20,
            "nested": {"token": REDACTED_SECRET},
            "fresh_secret": REDACTED_SECRET,
            "provider_api_key": "sk-new",
        });
        let redacted = redact_secrets_keeping_redacted(&submitted, &stored);
        assert_eq!(redacted["api_key"], "sk-live");
        assert_eq!(redacted["max_tokens"], 20);
        assert_eq!(redacted["nested"]["token"], "tok");
        // A placeholder with nothing stored behind it is dropped, not saved.
        assert!(redacted.get("fresh_secret").is_none(), "{redacted}");
        // A newly submitted credential is masked, never stored.
        assert_eq!(redacted["provider_api_key"], REDACTED_SECRET);
        assert!(!redacted.to_string().contains("sk-new"));
    }

    #[test]
    fn token_credentials_are_still_secrets() {
        let value = json!({
            "token": "t0",
            "access_token": "t1",
            "refresh_token": "t2",
            "api_token": "t3",
            "botToken": "t4",
            "auth": {"token": "t5", "enabled": true},
            "api_key": "k0",
            "private_key": "k1",
            "clientSecret": "s0",
            "maxTokens": 1024,
        });
        let redacted = redact_secrets_in_value(&value);
        for field in [
            "token",
            "access_token",
            "refresh_token",
            "api_token",
            "botToken",
            "api_key",
            "private_key",
            "clientSecret",
        ] {
            assert_eq!(
                redacted[field], REDACTED_SECRET,
                "`{field}` must stay redacted"
            );
        }
        // `auth` is a configuration table here; only its token is a secret.
        assert_eq!(redacted["auth"]["token"], REDACTED_SECRET);
        assert_eq!(redacted["auth"]["enabled"], true);
        // A token measurement survives even in camelCase.
        assert_eq!(redacted["maxTokens"], 1024);
        let text = redacted.to_string();
        for secret in ["t0", "t1", "t2", "t3", "t4", "t5", "k0", "k1", "s0"] {
            assert!(!text.contains(secret), "`{secret}` survived redaction");
        }
    }
}
