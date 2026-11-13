//! Watch streams: the committed conversation view for late-joining clients.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entry::Entry;
use crate::storage::DocumentRow;

/// Structural document/entry events folded onto the current view.
#[derive(Debug, Clone)]
pub enum WatchEvent {
    /// A document changed (already committed).
    Doc {
        conversation_id: String,
        kind: String,
        version: u64,
        data: Value,
    },
    /// An entry was appended (already committed).
    Entry {
        conversation_id: String,
        entry: Entry,
    },
    /// Root replacement (used when a consumer falls too far behind).
    Snapshot {
        conversation_id: String,
        docs: Vec<DocumentRow>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchCloseReason {
    Stopped,
    Cancelled,
    Ended,
    Failed,
}

/// Coding-agent-style stream event kinds for `watch_events`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamEventKind {
    MessageStart,
    MessageUpdate,
    ToolExecutionStart,
    ToolExecutionEnd,
    CompactionStart,
    CompactionEnd,
}

#[derive(Debug, Clone, Serialize)]
pub struct StreamEvent {
    pub seq: u64,
    pub conversation_id: String,
    pub kind: StreamEventKind,
    pub payload: Value,
}
