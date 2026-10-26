use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Event memory: Discrete occurrences / log-style records.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Event {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct EventKind;

impl MemoryKindMarker for EventKind {
    fn kind() -> MemoryKind { MemoryKind::Event }
    fn tier() -> CognitiveTier { CognitiveTier::Episodic }
}
