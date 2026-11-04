use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Social memory: Agent roles, handoffs, team decisions, comms.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Social {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct SocialKind;

impl MemoryKindMarker for SocialKind {
    fn kind() -> MemoryKind { MemoryKind::Social }
    fn tier() -> CognitiveTier { CognitiveTier::Semantic }
}
