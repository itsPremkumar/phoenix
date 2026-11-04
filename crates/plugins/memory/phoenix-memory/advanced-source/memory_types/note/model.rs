use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Note / scratch memory: Free-form jottings, temporary hypotheses.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Note {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct NoteKind;

impl MemoryKindMarker for NoteKind {
    fn kind() -> MemoryKind { MemoryKind::Note }
    fn tier() -> CognitiveTier { CognitiveTier::Working }
}
