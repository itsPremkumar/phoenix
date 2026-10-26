use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Task / plan memory: Steps, dependencies, status, unfinished work.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TaskPlan {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct TaskPlanKind;

impl MemoryKindMarker for TaskPlanKind {
    fn kind() -> MemoryKind { MemoryKind::TaskPlan }
    fn tier() -> CognitiveTier { CognitiveTier::Prospective }
}
