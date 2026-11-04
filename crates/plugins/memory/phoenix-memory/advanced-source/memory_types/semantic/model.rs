use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Semantic memory: General facts, concepts, definitions, world knowledge.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Semantic {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct SemanticKind;

impl MemoryKindMarker for SemanticKind {
    fn kind() -> MemoryKind { MemoryKind::Semantic }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
