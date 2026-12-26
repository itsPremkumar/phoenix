use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

use crate::error::{SubagentError, SubagentResult};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SubagentEvent {
    Created {
        run_id: String,
        preset: Option<String>,
        role: Option<String>,
        strategy: String,
    },
    Routed {
        run_id: String,
        route: serde_json::Value,
    },
    Authorized {
        run_id: String,
    },
    Started {
        run_id: String,
    },
    Progress {
        run_id: String,
        note: String,
    },
    Verifying {
        run_id: String,
    },
    Verified {
        run_id: String,
        approved: bool,
        score: f64,
        reasons: Vec<String>,
    },
    Completed {
        run_id: String,
        summary: String,
    },
    Failed {
        run_id: String,
        error: String,
        class: String,
    },
    Cancelled {
        run_id: String,
        by: String,
    },
    Resumed {
        run_id: String,
    },
    Paused {
        run_id: String,
        reason: String,
    },
    Closed {
        run_id: String,
    },
}

impl SubagentEvent {
    pub fn run_id(&self) -> &str {
        match self {
            SubagentEvent::Created { run_id, .. }
            | SubagentEvent::Routed { run_id, .. }
            | SubagentEvent::Authorized { run_id }
            | SubagentEvent::Started { run_id }
            | SubagentEvent::Progress { run_id, .. }
            | SubagentEvent::Verifying { run_id }
            | SubagentEvent::Verified { run_id, .. }
            | SubagentEvent::Completed { run_id, .. }
            | SubagentEvent::Failed { run_id, .. }
            | SubagentEvent::Cancelled { run_id, .. }
            | SubagentEvent::Resumed { run_id }
            | SubagentEvent::Paused { run_id, .. }
            | SubagentEvent::Closed { run_id } => run_id,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            SubagentEvent::Created { .. } => "created",
            SubagentEvent::Routed { .. } => "routed",
            SubagentEvent::Authorized { .. } => "authorized",
            SubagentEvent::Started { .. } => "started",
            SubagentEvent::Progress { .. } => "progress",
            SubagentEvent::Verifying { .. } => "verifying",
            SubagentEvent::Verified { .. } => "verified",
            SubagentEvent::Completed { .. } => "completed",
            SubagentEvent::Failed { .. } => "failed",
            SubagentEvent::Cancelled { .. } => "cancelled",
            SubagentEvent::Resumed { .. } => "resumed",
            SubagentEvent::Paused { .. } => "paused",
            SubagentEvent::Closed { .. } => "closed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub seq: u64,
    pub recorded_at: chrono::DateTime<chrono::Utc>,
    pub event: SubagentEvent,
}

#[async_trait::async_trait]
pub trait EventSink: Send + Sync {
    async fn append(&self, event: SubagentEvent) -> SubagentResult<u64>;
    async fn list(&self, run_id: &str) -> SubagentResult<Vec<JournalEntry>>;
    async fn list_after(&self, run_id: &str, after_seq: u64) -> SubagentResult<Vec<JournalEntry>> {
        Ok(self
            .list(run_id)
            .await?
            .into_iter()
            .filter(|entry| entry.seq > after_seq)
            .collect())
    }
}

#[derive(Clone)]
pub struct InMemoryEventSink {
    entries: Arc<RwLock<BTreeMap<String, Vec<JournalEntry>>>>,
    next_seq: Arc<RwLock<u64>>,
    capacity: usize,
}

impl InMemoryEventSink {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: Arc::new(RwLock::new(BTreeMap::new())),
            next_seq: Arc::new(RwLock::new(1)),
            capacity: capacity.max(1),
        }
    }

    pub fn len_for(&self, run_id: &str) -> usize {
        self.entries
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(run_id)
            .map(Vec::len)
            .unwrap_or(0)
    }
}

#[async_trait::async_trait]
impl EventSink for InMemoryEventSink {
    async fn append(&self, event: SubagentEvent) -> SubagentResult<u64> {
        let seq = {
            let mut next = self
                .next_seq
                .write()
                .unwrap_or_else(|error| error.into_inner());
            let seq = *next;
            *next = next
                .checked_add(1)
                .ok_or_else(|| SubagentError::Other("event sequence overflowed".into()))?;
            seq
        };
        let entry = JournalEntry {
            seq,
            recorded_at: chrono::Utc::now(),
            event,
        };
        let mut entries = self
            .entries
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let journal = entries.entry(entry.event.run_id().to_string()).or_default();
        journal.push(entry);
        if journal.len() > self.capacity {
            let overflow = journal.len() - self.capacity;
            journal.drain(0..overflow);
        }
        Ok(seq)
    }

    async fn list(&self, run_id: &str) -> SubagentResult<Vec<JournalEntry>> {
        Ok(self
            .entries
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(run_id)
            .cloned()
            .unwrap_or_default())
    }
}

pub struct NullEventSink;

#[async_trait::async_trait]
impl EventSink for NullEventSink {
    async fn append(&self, _event: SubagentEvent) -> SubagentResult<u64> {
        Ok(0)
    }

    async fn list(&self, _run_id: &str) -> SubagentResult<Vec<JournalEntry>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn created(run: &str) -> SubagentEvent {
        SubagentEvent::Created {
            run_id: run.into(),
            preset: Some("deep-research".into()),
            role: Some("researcher".into()),
            strategy: "delegate".into(),
        }
    }

    #[tokio::test]
    async fn the_journal_orders_events_per_run() {
        let sink = InMemoryEventSink::new(100);
        let seq_a = sink.append(created("a")).await.unwrap();
        let seq_b = sink.append(created("b")).await.unwrap();
        let seq_a2 = sink
            .append(SubagentEvent::Started { run_id: "a".into() })
            .await
            .unwrap();
        assert!(seq_a2 > seq_a);
        assert!(seq_b > seq_a);

        let journal = sink.list("a").await.unwrap();
        assert_eq!(journal.len(), 2);
        assert_eq!(journal[0].event.kind(), "created");
        assert_eq!(journal[1].event.kind(), "started");

        let after = sink.list_after("a", seq_a).await.unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].event.kind(), "started");
        assert_eq!(sink.len_for("b"), 1);
    }

    #[tokio::test]
    async fn the_journal_is_bounded_per_run() {
        let sink = InMemoryEventSink::new(3);
        for _ in 0..10 {
            sink.append(created("chatty"))
                .await
                .expect("append always works");
        }
        assert_eq!(sink.len_for("chatty"), 3, "the oldest entries fell off");
    }

    #[tokio::test]
    async fn the_null_sink_is_a_silent_shim() {
        let sink = NullEventSink;
        assert_eq!(sink.append(created("x")).await.unwrap(), 0);
        assert!(sink.list("x").await.unwrap().is_empty());
    }
}
