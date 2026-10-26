use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Long-term memory: Persistent facts, knowledge, and user instructions.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LongTerm {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct LongTermKind;

impl MemoryKindMarker for LongTermKind {
    fn kind() -> MemoryKind { MemoryKind::LongTerm }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
