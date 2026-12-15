//! Shared repository plumbing (W1 dedup): the SurrealDB record-key extractors,
//! optional-text/datetime/hex helpers and the recall-weight contract that the
//! per-repository files previously carried as private copies.

use phoenix_core::PhoenixError;
use serde::Serialize;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, Value};

use crate::error::{SurrealError, SurrealResult};

/// Flatten a datastore error into [`PhoenixError::Storage`] while keeping the
/// error kind as a prefix (`"query: ..."`).
///
/// Repository call sites used to write `PhoenixError::Storage(error.to_string())`
/// themselves, which erased the [`SurrealError`] variant. This is the one
/// shared place that turns a typed engine error into the host error, so the
/// kind stays machine-readable (`SurrealError::kind`) instead of being lost in
/// free text.
pub fn storage_error(error: SurrealError) -> PhoenixError {
    PhoenixError::Storage(format!("{}: {error}", error.kind()))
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
        other => serde_json::to_string(other).unwrap_or_default(),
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

/// Lowercase hex encoding of a byte string (used for deterministic key material).
pub fn hex_encode(value: &str) -> String {
    value
        .as_bytes()
        .iter()
        .fold(String::new(), |mut encoded, byte| {
            use std::fmt::Write as _;
            let _ = write!(encoded, "{byte:02x}");
            encoded
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::PhoenixError;

    #[test]
    fn storage_errors_keep_their_kind() {
        let flattened = storage_error(SurrealError::Query("the statement failed".into()));
        let PhoenixError::Storage(message) = flattened else {
            panic!("a datastore error flattens to PhoenixError::Storage");
        };
        assert!(
            message.starts_with("query: "),
            "the kind prefixes the message: {message}"
        );
        assert!(
            message.contains("the statement failed"),
            "the original detail survives: {message}"
        );

        let transaction = storage_error(SurrealError::Transaction("deadlock".into()));
        let PhoenixError::Storage(message) = transaction else {
            panic!("a datastore error flattens to PhoenixError::Storage");
        };
        assert!(
            message.starts_with("transaction: "),
            "each variant keeps its own kind: {message}"
        );
    }
}
