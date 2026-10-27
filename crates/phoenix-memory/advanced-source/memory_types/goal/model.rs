use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Goal memory: Objectives, commitments, plans.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Goal {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct GoalKind;

impl MemoryKindMarker for GoalKind {
    fn kind() -> MemoryKind { MemoryKind::Goal }
    fn tier() -> CognitiveTier { CognitiveTier::Prospective }
}
