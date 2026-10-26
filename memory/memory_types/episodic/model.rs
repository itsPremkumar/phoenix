use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Episodic memory: What happened when: events, sequences, outcomes, lessons.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Episodic {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct EpisodicKind;

impl MemoryKindMarker for EpisodicKind {
    fn kind() -> MemoryKind { MemoryKind::Episodic }
    fn tier() -> CognitiveTier { CognitiveTier::Episodic }
}
