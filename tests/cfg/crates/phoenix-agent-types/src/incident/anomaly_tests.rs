// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\incident\anomaly.rs
// original inline module name: tests

    use super::*;

    fn timeout_event(subject: &str, time_ms: i64) -> IncidentEvent {
        IncidentEvent {
            time_ms,
            severity: IncidentSeverity::Error,
            category: IncidentCategory::Supervisor,
            event_class: "timeout".to_string(),
            subject: subject.to_string(),
            summary: format!("{subject} timeout"),
            tokens: Vec::new(),
        }
