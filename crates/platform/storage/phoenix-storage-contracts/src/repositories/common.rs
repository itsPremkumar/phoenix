//! Shared repository plumbing (W1 dedup): the SurrealDB record-key extractors,
//! optional-text/datetime/hex helpers and the recall-weight contract that the
//! per-repository files previously carried as private copies.

use phoenix_core::PhoenixError;
use serde::Serialize;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, Value};

use crate::error::{SurrealError, SurrealResult};

const RECORD_KEY_SERIALIZATION_ERROR_PREFIX: &str = "phoenix-record-key-serialization-error:";

/// Map a storage-layer error into the core error type without flattening its
/// kind: a retryable write conflict stays a [`PhoenixError::Conflict`], an
/// unreachable or unhealthy datastore is [`PhoenixError::Unavailable`], and
/// everything else is a [`PhoenixError::Storage`] failure.
pub fn storage_error(error: SurrealError) -> PhoenixError {
    if error.is_conflict() {
        return PhoenixError::Conflict(error.to_string());
    }
    match error.kind() {
        "connect" | "locked" | "health" => PhoenixError::Unavailable(error.to_string()),
        _ => PhoenixError::Storage(error.to_string()),
    }
}

/// Whether a flattened storage error describes a transient transaction conflict.
///
/// Retry callers use this after repository boundaries have converted a
/// [`SurrealError`] into [`PhoenixError`]. Both the typed conflict variant and
/// legacy storage errors are checked, while unrelated optimistic conflicts and
/// ordinary storage failures remain non-retryable.
pub fn is_retryable_transaction_conflict(error: &PhoenixError) -> bool {
    let message = match error {
        PhoenixError::Conflict(message) | PhoenixError::Storage(message) => message,
        _ => return false,
    };
    phoenix_surreal_engine::error::is_retryable_conflict(message)
}

/// Declares the standard two-field repository constructor (N-03).
///
/// Every Surreal repository is a cloneable store handle plus an owner scope;
/// only the store field name and type vary (`engine: SurrealEngine` in 21
/// repositories, `core: SurrealCoreStore` in 15). The expansion is exactly the
/// boilerplate those files carried:
///
/// ```ignore
/// pub fn new(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
///     Self {
///         engine,
///         owner_id: owner_id.into(),
///     }
/// }
/// ```
///
/// Divergent constructors (extra collaborators, a fixed owner scope, a nested
/// store, an `Option` owner) intentionally do not use this macro.
#[macro_export]
macro_rules! storage_repo_new {
    ($store:ident, $store_ty:ty) => {
        pub fn new($store: $store_ty, owner_id: impl Into<String>) -> Self {
            Self {
                $store,
                owner_id: owner_id.into(),
            }
        }
    };
}

/// String form of a record id's key (String/Uuid/Number pass through, anything
/// else serializes). Every repository previously carried a private copy.
pub fn record_key_from_key_ref(key: &RecordIdKey) -> String {
    match key {
        RecordIdKey::String(value) => value.clone(),
        RecordIdKey::Uuid(value) => value.to_string(),
        RecordIdKey::Number(value) => value.to_string(),
        other => match serde_json::to_string(other) {
            Ok(serialized) => serialized,
            Err(error) => format!("{RECORD_KEY_SERIALIZATION_ERROR_PREFIX}{error}"),
        },
    }
}

/// String form of a full record id's key.
pub fn record_key_from_id(id: &RecordId) -> String {
    record_key_from_key_ref(&id.key)
}

/// `None`/blank becomes SQL `NONE`; otherwise a trimmed string value.
pub fn optional_text(value: Option<&str>) -> Value {
    match value.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => Value::from_t(text.to_string()),
        None => Value::None,
    }
}

/// Strict RFC3339 parse with the shared record-shape error text.
pub fn parse_datetime(value: &str) -> SurrealResult<Datetime> {
    value
        .parse::<Datetime>()
        .map_err(|error| SurrealError::Record(format!("invalid RFC3339 datetime: {error}")))
}

fn lowercase_hex_digit(nibble: u8) -> char {
    let nibble = nibble & 0x0f;
    if nibble < 10 {
        char::from(b'0' + nibble)
    } else {
        char::from(b'a' + (nibble - 10))
    }
}

/// Lowercase hex encoding of a byte string (used for deterministic key material).
pub fn hex_encode(value: &str) -> String {
    value
        .as_bytes()
        .iter()
        .flat_map(|byte| {
            let byte = *byte;
            [
                lowercase_hex_digit(byte >> 4),
                lowercase_hex_digit(byte & 0x0f),
            ]
        })
        .collect()
}

/// The recall-weight contract shared by the memory substrate and recall paths
/// (previously two byte-identical definitions with their own serde defaults).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
pub struct RecallWeights {
    #[serde(default = "default_vector_weight")]
    pub vector: f32,
    #[serde(default = "default_text_weight")]
    pub text: f32,
    #[serde(default = "default_graph_weight")]
    pub graph: f32,
}

fn default_vector_weight() -> f32 {
    0.6
}

fn default_text_weight() -> f32 {
    0.3
}

fn default_graph_weight() -> f32 {
    0.1
}

impl Default for RecallWeights {
    fn default() -> Self {
        Self {
            vector: default_vector_weight(),
            text: default_text_weight(),
            graph: default_graph_weight(),
        }
    }
}

/// What a bounded conflict-retry loop should do after one failed attempt.
#[derive(Debug)]
pub enum RetryDecision {
    /// The error is a retryable conflict and attempts remain: back off for the
    /// duration, then run the attempt again.
    RetryAfter(std::time::Duration),
    /// Stop retrying and return this error.
    Return(SurrealError),
}

/// Classify one failed attempt of a bounded conflict-retry loop.
///
/// A retryable conflict is retried with exponential backoff while attempts
/// remain; the final conflict becomes a [`SurrealError::Transaction`] naming
/// the operation instead of a panic. Every other error is returned unchanged
/// so a deterministic failure is never replayed.
pub fn conflict_retry_decision(
    operation: &str,
    attempt: u32,
    attempts: u32,
    error: SurrealError,
) -> RetryDecision {
    if !error.is_conflict() {
        return RetryDecision::Return(error);
    }
    if attempt.saturating_add(1) >= attempts.max(1) {
        return RetryDecision::Return(SurrealError::Transaction(format!(
            "retry budget exhausted for {operation}: {error}"
        )));
    }
    RetryDecision::RetryAfter(std::time::Duration::from_millis(10u64 << attempt.min(6)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::ErrorClass;

    #[test]
    fn storage_errors_keep_their_kind() {
        let conflict = storage_error(SurrealError::Transaction(
            "cannot commit: Transaction conflict".into(),
        ));
        assert!(matches!(conflict, PhoenixError::Conflict(_)));
        assert_eq!(conflict.class(), ErrorClass::Conflict);

        let unavailable = storage_error(SurrealError::Connect("socket closed".into()));
        assert!(matches!(unavailable, PhoenixError::Unavailable(_)));

        let storage = storage_error(SurrealError::Query("syntax error".into()));
        assert!(matches!(storage, PhoenixError::Storage(_)));
    }

    #[test]
    fn retryable_transaction_conflicts_include_typed_and_legacy_storage_errors() {
        let typed_conflict = storage_error(SurrealError::Transaction(
            "Transaction conflict while committing".into(),
        ));
        let legacy_storage_conflict = PhoenixError::Storage("write conflict can be retried".into());

        assert!(is_retryable_transaction_conflict(&typed_conflict));
        assert!(is_retryable_transaction_conflict(&legacy_storage_conflict));
    }

    #[test]
    fn ordinary_conflicts_and_storage_errors_are_not_retryable() {
        let non_transient_conflict = PhoenixError::Conflict("optimistic version mismatch".into());
        let unique_key_conflict = PhoenixError::Conflict("record already exists".into());
        let storage_failure = PhoenixError::Storage("record decoding failed".into());
        let unavailable_conflict = PhoenixError::Unavailable("transaction conflict".into());

        assert!(!is_retryable_transaction_conflict(&non_transient_conflict));
        assert!(!is_retryable_transaction_conflict(&unique_key_conflict));
        assert!(!is_retryable_transaction_conflict(&storage_failure));
        assert!(!is_retryable_transaction_conflict(&unavailable_conflict));
    }

    #[test]
    fn retry_budget_check_does_not_overflow_at_maximum_attempt() {
        let decision = conflict_retry_decision(
            "persist",
            u32::MAX,
            u32::MAX,
            SurrealError::Transaction("Transaction conflict".into()),
        );

        assert!(matches!(
            decision,
            RetryDecision::Return(SurrealError::Transaction(message))
                if message.contains("retry budget exhausted for persist")
        ));
    }

    #[test]
    fn hex_encoding_is_lowercase_and_uses_utf8_bytes() {
        assert_eq!(hex_encode("Phoenix"), "50686f656e6978");
        assert_eq!(hex_encode("é"), "c3a9");
    }
}
