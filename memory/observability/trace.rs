use serde::{Deserialize, Serialize};
use std::sync::Mutex;

use crate::core::{RecallMode, Timestamp};

/// A bounded, redacted recall trace: what was asked, which modes ran, which record
/// ids surfaced, and the latency. Kept in-memory (recent N) by default.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecallTrace {
    pub mode: RecallMode,
    pub query_len: usize,
    pub candidate_ids: Vec<String>,
    pub final_hit_ids: Vec<String>,
    pub latency_ms: u64,
    pub at: Timestamp,
}

/// Ring buffer of recent traces (bounded retention).
#[derive(Default)]
pub struct TraceSink {
    inner: Mutex<Vec<RecallTrace>>,
    cap: usize,
}

impl TraceSink {
    pub fn new(cap: usize) -> Self {
        TraceSink {
            inner: Mutex::new(Vec::with_capacity(cap)),
            cap,
        }
    }

    pub fn record(&self, t: RecallTrace) {
        let mut g = self.inner.lock().unwrap();
        if g.len() >= self.cap {
            g.remove(0);
        }
        g.push(t);
    }

    pub fn recent(&self) -> Vec<RecallTrace> {
        self.inner.lock().unwrap().clone()
    }
}

/// Convenience: build a trace from a recall result.
pub fn trace_of<T>(mode: RecallMode, query: &str, hits: &[crate::core::RecallHit<T>], latency_ms: u64) -> RecallTrace {
    RecallTrace {
        mode,
        query_len: query.len(),
        candidate_ids: hits.iter().map(|h| h.record.id.clone()).collect(),
        final_hit_ids: hits.iter().map(|h| h.record.id.clone()).collect(),
        latency_ms,
        at: Timestamp::now(),
    }
}
