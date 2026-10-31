// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-supervisor\src\health.rs
// original inline module name: unit

    use super::*;

    #[test]
    fn a_healthy_state_is_the_only_one_that_is_healthy() {
        assert!(HealthState::Healthy.is_healthy());
        assert!(!HealthState::Degraded.is_healthy());
        assert!(!HealthState::Unreachable.is_healthy());
    }

    #[test]
    fn the_labels_are_stable() {
        assert_eq!(HealthState::Healthy.as_str(), "healthy");
        assert_eq!(HealthState::Degraded.as_str(), "degraded");
        assert_eq!(HealthState::Unreachable.as_str(), "unreachable");
    }

    #[test]
    fn an_empty_body_is_summarised_by_the_status() {
        let summary = summarize("", "200 OK");
        assert!(summary.contains("200 OK"));
    }

    #[test]
    fn a_long_body_is_truncated() {
        let body = "x".repeat(1000);
        let summary = summarize(&body, "503 Service Unavailable");
        assert!(summary.len() < 300);
    }
