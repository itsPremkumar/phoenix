use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Spatial memory: File / directory / repo topology.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Spatial {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct SpatialKind;

impl MemoryKindMarker for SpatialKind {
    fn kind() -> MemoryKind { MemoryKind::Spatial }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
