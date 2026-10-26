use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Shared memory: Swarm / team / multi-agent common store.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Shared {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct SharedKind;

impl MemoryKindMarker for SharedKind {
    fn kind() -> MemoryKind { MemoryKind::Shared }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
