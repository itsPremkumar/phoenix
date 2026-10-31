// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-events\src\coalesce.rs
// original inline module name: tests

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
