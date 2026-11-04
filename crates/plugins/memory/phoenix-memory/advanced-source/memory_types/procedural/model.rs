use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Procedural memory: How-to: skills, workflows, tool-use strategies.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Procedural {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ProceduralKind;

impl MemoryKindMarker for ProceduralKind {
    fn kind() -> MemoryKind { MemoryKind::Procedural }
    fn tier() -> CognitiveTier { CognitiveTier::Procedural }
}
