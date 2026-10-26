use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Parametric memory: Model IDs, adapter versions, tool config.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Parametric {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ParametricKind;

impl MemoryKindMarker for ParametricKind {
    fn kind() -> MemoryKind { MemoryKind::Parametric }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
