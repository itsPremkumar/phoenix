use std::sync::Arc;

use async_stream::stream;
use futures_util::Stream;
use parking_lot::Mutex;

use crate::error::Result;
use crate::storage::SwarmStore;
use crate::types::*;

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct EventCursor {
    pub after_seq: EventSeq,
    pub batch: usize,
}

impl EventCursor {
    pub fn new(batch: usize) -> Self {
        EventCursor {
            after_seq: 0,
            batch: batch.max(1),
        }
    }
}

pub fn stream_events(
    store: Arc<dyn SwarmStore>,
    cursor: Arc<Mutex<EventCursor>>,
) -> impl Stream<Item = SwarmEvent> {
    stream! {
        loop {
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

            {
                let mut c = cursor.lock();
                if max_seq > c.after_seq {
                    c.after_seq = max_seq;
                }
            }
        }
    }
}

pub async fn fetch_since(
    store: &dyn SwarmStore,
    after_seq: EventSeq,
    batch: usize,
) -> Result<Vec<SwarmEvent>> {
    store.replay_events(after_seq, batch.max(1)).await
}
