use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Working memory: Current prompt, scratchpad, active tool state for the turn.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Working {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct WorkingKind;

impl MemoryKindMarker for WorkingKind {
    fn kind() -> MemoryKind { MemoryKind::Working }
    fn tier() -> CognitiveTier { CognitiveTier::Working }
}
