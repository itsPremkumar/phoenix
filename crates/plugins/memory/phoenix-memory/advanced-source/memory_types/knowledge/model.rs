use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Knowledge memory: Entities, relationships, documentation.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Knowledge {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct KnowledgeKind;

impl MemoryKindMarker for KnowledgeKind {
    fn kind() -> MemoryKind { MemoryKind::Knowledge }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
