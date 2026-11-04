use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Declarative memory: Explicitly stated knowledge (told, not inferred).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Declarative {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct DeclarativeKind;

impl MemoryKindMarker for DeclarativeKind {
    fn kind() -> MemoryKind { MemoryKind::Declarative }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
