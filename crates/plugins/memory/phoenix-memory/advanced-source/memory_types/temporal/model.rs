use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Temporal memory: Timelines, deadlines, ordering, expiry.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Temporal {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct TemporalKind;

impl MemoryKindMarker for TemporalKind {
    fn kind() -> MemoryKind { MemoryKind::Temporal }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
