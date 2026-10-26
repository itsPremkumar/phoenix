use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Preference memory: User likes/dislikes, style, consent settings.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Preference {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct PreferenceKind;

impl MemoryKindMarker for PreferenceKind {
    fn kind() -> MemoryKind { MemoryKind::Preference }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
