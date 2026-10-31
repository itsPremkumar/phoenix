// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-events\src\log.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_cursor_is_monotonic() {
        let start = EventCursor::start();
        assert!(start.next() > start);
        assert!(EventCursor::of(10) < EventCursor::of(11));
    }

    #[test]
    fn events_are_read_in_order_after_a_cursor() {
        let log = DurableEventLog::new(100);
        for index in 0..5 {
            log.append(
                RuntimeEventKind::RunStarted,
                &format!("run {index}"),
                "2026-10-20T00:00:00Z",
            );
        }
        let events = log.read_after(EventCursor::start(), 10).unwrap();
        assert_eq!(events.len(), 5);
        assert_eq!(events[0].cursor, EventCursor::of(1));
        assert_eq!(events[4].cursor, EventCursor::of(5));
