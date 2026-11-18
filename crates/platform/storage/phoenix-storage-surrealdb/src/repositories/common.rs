//! Shared repository plumbing (W1 dedup): the SurrealDB record-key extractors,
//! optional-text/datetime/hex helpers and the recall-weight contract that the
//! per-repository files previously carried as private copies.

use serde::Serialize;
use surrealdb::types::{Datetime, RecordId, RecordIdKey, Value};

use crate::error::{SurrealError, SurrealResult};

/// String form of a record id's key (String/Uuid/Number pass through, anything
/// else serializes). Every repository previously carried a private copy.
pub(crate) fn record_key_from_key_ref(key: &RecordIdKey) -> String {
    match key {
        RecordIdKey::String(value) => value.clone(),
        RecordIdKey::Uuid(value) => value.to_string(),
        RecordIdKey::Number(value) => value.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// String form of a full record id's key.
pub(crate) fn record_key_from_id(id: &RecordId) -> String {
    record_key_from_key_ref(&id.key)
}

/// `None`/blank becomes SQL `NONE`; otherwise a trimmed string value.
pub(crate) fn optional_text(value: Option<&str>) -> Value {
    match value.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => Value::from_t(text.to_string()),
        None => Value::None,
    }
}

/// Strict RFC3339 parse with the shared record-shape error text.
pub(crate) fn parse_datetime(value: &str) -> SurrealResult<Datetime> {
    value
        .parse::<Datetime>()
        .map_err(|error| SurrealError::Record(format!("invalid RFC3339 datetime: {error}")))
}

/// Lowercase hex encoding of a byte string (used for deterministic key material).
pub(crate) fn hex_encode(value: &str) -> String {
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
