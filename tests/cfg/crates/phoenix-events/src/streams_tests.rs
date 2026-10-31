// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-events\src\streams.rs
// original inline module name: tests

    use super::*;
    use crate::log::RuntimeEventKind;

    fn event(cursor: u64, summary: &str) -> RuntimeEvent {
        RuntimeEvent {
            cursor: EventCursor::of(cursor),
            kind: RuntimeEventKind::RunStarted,
            summary: summary.to_string(),
            owner_id: None,
            occurred_at: "2026-10-20T00:00:00Z".to_string(),
        }
    }

    /// An event that belongs to an owner.
    fn owned_event(cursor: u64, owner: &str, summary: &str) -> RuntimeEvent {
        RuntimeEvent {
            owner_id: Some(owner.to_string()),
            ..event(cursor, summary)
        }
    }

    #[test]
    fn a_consumer_receives_the_events_after_its_cursor() {
        let stream = EventStream::new(100);
        stream.publish(event(1, "one"));
        stream.publish(event(2, "two"));
        let consumer = StreamConsumer {
            id: "c1".to_string(),
            owner_id: None,
        };
        let outcome = stream.receive(&consumer, EventCursor::start(), 10);
        match outcome {
            EventOutcome::Events { events, cursor, .. } => {
                assert_eq!(events.len(), 2);
                assert_eq!(cursor, EventCursor::of(2));
            }
            other => panic!("expected events, got {other:?}"),
        }
