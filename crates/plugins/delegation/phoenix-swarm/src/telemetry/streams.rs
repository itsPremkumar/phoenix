//! Resumable, duplicate-tolerant event streams for the operator.
//!
//! The operator persists an [`EventCursor`] (the last `seq` it has durably
//! processed) and re-enters with it after a crash or restart. Because the store
//! returns only events with `seq > after_seq`, resuming can never replay an
//! already-delivered event, and advancing the cursor by the maximum `seq` seen
//! in each batch guarantees no gaps.

use std::sync::Arc;

use async_stream::stream;
use futures_util::Stream;
use parking_lot::Mutex;

use crate::error::Result;
use crate::storage::SwarmStore;
use crate::types::*;

/// A resume cursor the operator persists to avoid gaps or duplicates.
///
/// `after_seq` is the last sequence the consumer has durably processed; the next
/// pull fetches `seq > after_seq`. `batch` caps how many events a single pull
/// returns.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct EventCursor {
    /// Resume strictly after this sequence.
    pub after_seq: EventSeq,
    /// Maximum events returned per batch/pull.
    pub batch: usize,
}

impl EventCursor {
    /// Build a cursor starting at the beginning of the log with `batch` size.
    pub fn new(batch: usize) -> Self {
        EventCursor {
            after_seq: 0,
            batch: batch.max(1),
        }
    }
}

/// A resumable, duplicate-free stream of [`SwarmEvent`]s.
///
/// Yields events with `seq > cursor.after_seq`, in ascending order. After each
/// batch it advances `cursor.after_seq` to the maximum `seq` delivered, so a
/// consumer that persists the cursor and restarts later resumes exactly where
/// it left off — no duplicates, no gaps. When the backlog is drained the stream
/// ends; call again with the persisted cursor to pick up new events.
///
/// The lock on `cursor` is never held across an `.await`, so this is safe to
/// share across tasks.
pub fn stream_events(
    store: Arc<dyn SwarmStore>,
    cursor: Arc<Mutex<EventCursor>>,
) -> impl Stream<Item = SwarmEvent> {
    stream! {
        loop {
            // Read the resume point without holding the lock across await.
            let (after, batch) = {
                let c = cursor.lock();
                (c.after_seq, c.batch)
            };

            let evs = match store.replay_events(after, batch).await {
                Ok(v) => v,
                Err(_) => break,
            };
            if evs.is_empty() {
                break;
            }

            let max_seq = evs.iter().map(|e| e.seq).max().unwrap_or(after);

            for e in evs {
                yield e;
            }

            // Advance the cursor past everything just delivered (monotonic).
            {
                let mut c = cursor.lock();
                if max_seq > c.after_seq {
                    c.after_seq = max_seq;
                }
            }
        }
    }
}

/// One-shot fetch helper: returns up to `batch` events with `seq > after_seq`.
///
/// Simpler than [`stream_events`] when the caller just wants a single window
/// (e.g. a paginated API response) rather than a long-lived stream.
pub async fn fetch_since(
    store: &dyn SwarmStore,
    after_seq: EventSeq,
    batch: usize,
) -> Result<Vec<SwarmEvent>> {
    store.replay_events(after_seq, batch.max(1)).await
}
