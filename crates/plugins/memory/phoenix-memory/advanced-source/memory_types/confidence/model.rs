use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Confidence memory: Source reliability, conflicts, calibration.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Confidence {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ConfidenceKind;

impl MemoryKindMarker for ConfidenceKind {
    fn kind() -> MemoryKind { MemoryKind::Confidence }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
