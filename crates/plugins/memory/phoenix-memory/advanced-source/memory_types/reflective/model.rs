use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Reflective memory: Lessons learned, mistakes, strategy changes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reflective {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ReflectiveKind;

impl MemoryKindMarker for ReflectiveKind {
    fn kind() -> MemoryKind { MemoryKind::Reflective }
    fn tier() -> CognitiveTier { CognitiveTier::Episodic }
}
