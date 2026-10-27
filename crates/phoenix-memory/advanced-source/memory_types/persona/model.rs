use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Persona / self memory: Agent identity, role, operating rules (blocks).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Persona {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct PersonaKind;

impl MemoryKindMarker for PersonaKind {
    fn kind() -> MemoryKind { MemoryKind::Persona }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
