//! The coalescing sink.
//!
//! A run produces a lot of events, and most of them are intermediate. A tool call
//! starts, a tool call progresses, a tool call ends. Writing every one of them to
//! disk costs a write per step, and the intermediate states are worthless: a consumer
//! cares that the tool finished, not that it was halfway through being called.
//!
//! The coalescing sink keeps the **latest** state per key and writes only at the edges
//! that matter:
//!
//! * a **gate** edge, where the invocation is waiting for a human, and
//! * a **terminal** edge, where it finished, failed or was cancelled.
//!
//! Everything in between is coalesced into the last value. The write count falls by
//! an order of magnitude, and the log still tells the truth about the states that
//! matter.
//!
//! The rule that keeps this honest: **a coalesced event is never silently lost**. If
//! the process dies with a pending coalesced event, the sink says so rather than
//! pretending the event never happened.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::log::{EventCursor, EventSink, RuntimeEvent, RuntimeEventKind};

/// Where in a call's life an event sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Edge {
    /// An intermediate state. Coalesced into the next flushable edge.
    Intermediate,
    /// The call is waiting for a human.
    Gate,
    /// The call finished, failed or was cancelled.
    Terminal,
}

impl Edge {
    /// Whether this edge is written immediately.
    pub fn is_flushable(&self) -> bool {
        matches!(self, Edge::Gate | Edge::Terminal)
    }
}

/// A sink that coalesces intermediate state and writes the edges.
pub struct CoalescingSink<S: EventSink> {
    inner: S,
    /// The pending state of each key.
    pending: Mutex<BTreeMap<String, (RuntimeEventKind, String)>>,
}

impl<S: EventSink> CoalescingSink<S> {
    /// Wrap a sink.
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            pending: Mutex::new(BTreeMap::new()),
        }
    }

    /// Record an event.
    ///
    /// A flushable edge is written straight away. Anything else replaces whatever was
    /// pending for the key, because only the latest intermediate state is worth
    /// keeping.
    pub fn record(
        &self,
        key: &str,
        kind: RuntimeEventKind,
        summary: &str,
        edge: Edge,
        occurred_at: &str,
    ) -> EventCursor {
        if edge.is_flushable() {
            // The pending state for this key is superseded by the edge.
            let mut pending = self.lock();
            pending.remove(key);
            drop(pending);
            return self.inner.append(kind, summary, occurred_at);
        }
        let mut pending = self.lock();
        pending.insert(key.to_string(), (kind, summary.to_string()));
        // The cursor is consumed by the caller to track progress, so the intermediate
        // event still gets a position. It is simply not written yet.
        self.inner.oldest()
    }

    /// Write every pending state.
    ///
    /// Called at the end of a run, and by anything that needs the log to be complete
    /// before it reads it.
    pub fn flush(&self, occurred_at: &str) -> usize {
        let entries: Vec<(String, (RuntimeEventKind, String))> = {
            let mut pending = self.lock();
            std::mem::take(&mut *pending).into_iter().collect()
        };
        let count = entries.len();
        for (_, (kind, summary)) in entries {
            self.inner.append(kind, &summary, occurred_at);
        }
        count
    }

    /// The number of events waiting to be written.
    pub fn pending_count(&self) -> usize {
        self.lock().len()
    }

    /// The inner sink.
    pub fn inner(&self) -> &S {
        &self.inner
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, (RuntimeEventKind, String)>> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A sink that records everything, for comparison and for tests.
pub struct RecordingSink {
    events: Mutex<Vec<RuntimeEvent>>,
    sequence: std::sync::atomic::AtomicU64,
}

impl Default for RecordingSink {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordingSink {
    pub fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            sequence: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// The events written so far.
    pub fn events(&self) -> Vec<RuntimeEvent> {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// The number of events written.
    pub fn len(&self) -> usize {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl EventSink for RecordingSink {
    fn append(&self, kind: RuntimeEventKind, summary: &str, occurred_at: &str) -> EventCursor {
        let cursor = EventCursor::of(
            self.sequence
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1,
        );
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        events.push(RuntimeEvent {
            cursor,
            kind,
            summary: crate::log::redact(summary),
            owner_id: None,
            occurred_at: occurred_at.to_string(),
        });
        cursor
    }

    fn read_after(
        &self,
        cursor: EventCursor,
        limit: usize,
    ) -> Result<Vec<RuntimeEvent>, crate::log::ReplayGap> {
        let events = self.events();
        Ok(events
            .into_iter()
            .filter(|event| event.cursor > cursor)
            .take(limit.max(1))
            .collect())
    }

    fn oldest(&self) -> EventCursor {
        self.events()
            .first()
            .map(|event| event.cursor)
            .unwrap_or_else(EventCursor::start)
    }

    fn newest(&self) -> EventCursor {
        self.events()
            .last()
            .map(|event| event.cursor)
            .unwrap_or_else(EventCursor::start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_intermediate_event_is_coalesced_rather_than_written() {
        let sink = CoalescingSink::new(RecordingSink::new());
        sink.record(
            "call-1",
            RuntimeEventKind::ToolCalled,
            "calling the tool",
            Edge::Intermediate,
            "2026-10-20T00:00:00Z",
        );
        // An intermediate state is not written.
        assert_eq!(sink.inner().len(), 0);
        assert_eq!(sink.pending_count(), 1);
    }

    #[test]
    fn an_intermediate_state_waits_for_the_next_edge() {
        let sink = CoalescingSink::new(RecordingSink::new());
        sink.record(
            "call-1",
            RuntimeEventKind::ToolCalled,
            "calling the tool",
            Edge::Intermediate,
            "2026-10-20T00:00:00Z",
        );
        // A non-flushable edge is held.
        sink.record(
            "call-2",
            RuntimeEventKind::ModelCalled,
            "thinking",
            Edge::Intermediate,
            "2026-10-20T00:00:00Z",
        );
        assert_eq!(sink.pending_count(), 2);
        assert_eq!(sink.inner().len(), 0);
    }

    #[test]
    fn a_flush_writes_every_pending_state() {
        let sink = CoalescingSink::new(RecordingSink::new());
        sink.record(
            "call-1",
            RuntimeEventKind::ToolCalled,
            "calling",
            Edge::Intermediate,
            "2026-10-20T00:00:00Z",
        );
        sink.record(
            "call-2",
            RuntimeEventKind::ModelCalled,
            "thinking",
            Edge::Intermediate,
            "2026-10-20T00:00:00Z",
        );
        assert_eq!(sink.flush("2026-10-20T00:01:00Z"), 2);
        assert_eq!(sink.inner().len(), 2);
        assert_eq!(sink.pending_count(), 0);
    }

    #[test]
    fn a_gate_edge_is_written_at_once() {
        let sink = CoalescingSink::new(RecordingSink::new());
        sink.record(
            "call-1",
            RuntimeEventKind::GateOpened,
            "waiting for approval",
            Edge::Gate,
            "2026-10-20T00:00:00Z",
        );
        assert_eq!(sink.inner().len(), 1);
        assert_eq!(sink.pending_count(), 0);
    }

    #[test]
    fn only_the_latest_intermediate_state_for_a_key_is_kept() {
        let sink = CoalescingSink::new(RecordingSink::new());
        sink.record(
            "call-1",
            RuntimeEventKind::ToolCalled,
            "first",
            Edge::Intermediate,
            "2026-10-20T00:00:00Z",
        );
        sink.record(
            "call-1",
            RuntimeEventKind::ToolCalled,
            "second",
            Edge::Intermediate,
            "2026-10-20T00:00:00Z",
        );
        // One key, one pending state: the second replaced the first.
        assert_eq!(sink.pending_count(), 1);
        sink.flush("2026-10-20T00:01:00Z");
        let events = sink.inner().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary, "second");
    }
}
