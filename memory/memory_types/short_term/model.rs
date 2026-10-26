use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Short-term memory: Recent conversation, current-session decisions, transient prefs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ShortTerm {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ShortTermKind;

impl MemoryKindMarker for ShortTermKind {
    fn kind() -> MemoryKind { MemoryKind::ShortTerm }
    fn tier() -> CognitiveTier { CognitiveTier::Working }
}
