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

impl WatchEvent {
    /// The conversation this event belongs to.
    ///
    /// The harness publishes every conversation on one process-global channel,
    /// so a subscriber watching one conversation must drop the events whose id
    /// does not match its own - otherwise it receives other conversations'
    /// document contents.
    #[must_use]
    pub fn conversation_id(&self) -> &str {
        match self {
            Self::Doc {
                conversation_id, ..
            }
            | Self::Entry {
                conversation_id, ..
            }
            | Self::Snapshot {
                conversation_id, ..
            } => conversation_id,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::EntryData;
    use serde_json::json;

    #[test]
    fn every_variant_reports_its_conversation() {
        let doc = WatchEvent::Doc {
            conversation_id: "c1".into(),
            kind: "agent".into(),
            version: 1,
            data: json!({}),
        };
        let entry = WatchEvent::Entry {
            conversation_id: "c2".into(),
            entry: Entry::new(Entry::USER, EntryData::Reset { note: None }, 0),
        };
        let snapshot = WatchEvent::Snapshot {
            conversation_id: "c3".into(),
            docs: Vec::new(),
        };
        assert_eq!(doc.conversation_id(), "c1");
        assert_eq!(entry.conversation_id(), "c2");
        assert_eq!(snapshot.conversation_id(), "c3");
    }
}
