use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Prospective memory: Future intentions, reminders, scheduled follow-ups.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Prospective {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ProspectiveKind;

impl MemoryKindMarker for ProspectiveKind {
    fn kind() -> MemoryKind { MemoryKind::Prospective }
    fn tier() -> CognitiveTier { CognitiveTier::Prospective }
}
