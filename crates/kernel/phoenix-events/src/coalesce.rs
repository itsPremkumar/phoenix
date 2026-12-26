use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::log::{EventCursor, EventSink, RuntimeEvent, RuntimeEventKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Edge {
    Intermediate,
    Gate,
    Terminal,
}

impl Edge {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn is_flushable(&self) -> bool {
        matches!(self, Edge::Gate | Edge::Terminal)
    }
}

#[derive(Debug)]
pub struct CoalescingSink<S: EventSink> {
    inner: S,
    pending: Mutex<BTreeMap<String, (RuntimeEventKind, String)>>,
}

impl<S: EventSink> CoalescingSink<S> {
    #[must_use]
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            pending: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn record(
        &self,
        key: &str,
        kind: RuntimeEventKind,
        summary: &str,
        edge: Edge,
        occurred_at: &str,
    ) -> EventCursor {
        if edge.is_flushable() {
            let mut pending = self.lock();
            pending.remove(key);
            drop(pending);
            return self.inner.append(kind, summary, occurred_at);
        }
        let mut pending = self.lock();
        pending.insert(key.to_string(), (kind, summary.to_string()));
        self.inner.oldest()
    }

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

    pub fn pending_count(&self) -> usize {
        self.lock().len()
    }

    pub fn inner(&self) -> &S {
        &self.inner
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, (RuntimeEventKind, String)>> {
        self.pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Debug)]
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
    #[must_use]
    pub fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            sequence: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub fn events(&self) -> Vec<RuntimeEvent> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn len(&self) -> usize {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
            .map_or_else(EventCursor::start, |event| event.cursor)
    }

    fn newest(&self) -> EventCursor {
        self.events()
            .last()
            .map_or_else(EventCursor::start, |event| event.cursor)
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
        assert_eq!(sink.pending_count(), 1);
        sink.flush("2026-10-20T00:01:00Z");
        let events = sink.inner().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary, "second");
    }
}
