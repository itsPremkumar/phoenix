use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Project memory: Architecture, decisions, bugs, build/test history.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Project {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ProjectKind;

impl MemoryKindMarker for ProjectKind {
    fn kind() -> MemoryKind { MemoryKind::Project }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
