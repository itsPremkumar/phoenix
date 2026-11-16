use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entry::Entry;
use crate::storage::DocumentRow;

#[derive(Debug, Clone)]
pub enum WatchEvent {
    Doc {
        conversation_id: String,
        kind: String,
        version: u64,
        data: Value,
    },
    Entry {
        conversation_id: String,
        entry: Entry,
    },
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
