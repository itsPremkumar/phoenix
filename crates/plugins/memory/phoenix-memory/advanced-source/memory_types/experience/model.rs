use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Experience memory: What worked/failed, evidence, replays.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Experience {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ExperienceKind;

impl MemoryKindMarker for ExperienceKind {
    fn kind() -> MemoryKind { MemoryKind::Experience }
    fn tier() -> CognitiveTier { CognitiveTier::Episodic }
}
