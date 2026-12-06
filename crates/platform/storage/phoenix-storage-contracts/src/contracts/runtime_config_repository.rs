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
/// Keys are matched case-insensitively after normalizing `-` to `_`:
/// `password`, `passwd`, `secret`, `token`, `credential`, `authorization` and
/// `apikey` anywhere in the key, plus `key` when paired with `api`, `private`,
/// `access`, `signing`, `encryption`, `master` or `auth` (so `api_key`,
/// `private-key` and `access_key_id` are redacted while a benign `sort_key`
/// is not). Arrays and nested objects are walked; non-object values are
/// returned unchanged.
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

fn is_secret_key(key: &str) -> bool {
    let normalized = key.to_ascii_lowercase().replace('-', "_");
    if [
        "password",
        "passwd",
        "secret",
        "token",
        "credential",
        "authorization",
        "apikey",
    ]
    .iter()
    .any(|marker| normalized.contains(*marker))
    {
        return true;
    }
    let components: Vec<&str> = normalized
        .split('_')
        .filter(|component| !component.is_empty())
        .collect();
    components
        .iter()
        .any(|component| matches!(*component, "key" | "keys"))
        && components.iter().any(|component| {
            matches!(
                *component,
                "api" | "private" | "access" | "signing" | "encryption" | "master" | "auth"
            )
        })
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
}
