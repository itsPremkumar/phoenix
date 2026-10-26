use serde::{ Deserialize, Serialize };
use crate::core::{ CognitiveTier, MemoryKind, MemoryKindMarker };

/// Conversational memory: Dialogue turns and chat history.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Conversational {
    /// Primary text payload for this memory record.
    pub content: String,
    /// Optional structured detail (JSON) for type-specific fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// Binds this model to its `MemoryKind` + `CognitiveTier`.
pub struct ConversationalKind;

impl MemoryKindMarker for ConversationalKind {
    fn kind() -> MemoryKind { MemoryKind::Conversational }
    fn tier() -> CognitiveTier { CognitiveTier::Episodic }
}
