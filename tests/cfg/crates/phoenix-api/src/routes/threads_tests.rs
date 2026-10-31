// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\threads.rs
// original inline module name: run_event_tests

    use super::*;

    fn event(seq: i64, kind: &str, payload: &str) -> EventRow {
        EventRow {
            id: format!("event-{seq}"),
            run_id: "run-1".into(),
            seq,
            kind: kind.into(),
            severity: "info".into(),
            message: format!("message-{seq}"),
            payload: payload.into(),
            created_at: "2026-10-23T00:00:00Z".into(),
        }
