// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-observability\src\lib.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::{EventKind, Severity};

    fn bus() -> EventBus {
        EventBus::new(8, Arc::new(Metrics::new()))
    }

    #[test]
    fn events_are_buffered_with_a_cap() {
        let bus = bus();
        for i in 0..20 {
            bus.emit(PhoenixEvent::new(
                EventKind::Log,
                Severity::Info,
                format!("event {i}"),
            ));
        }
        let history = bus.history(None, 100);
        assert_eq!(history.len(), 8);
        assert_eq!(history.last().unwrap().message, "event 19");
        assert_eq!(history.first().unwrap().message, "event 12");
