// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-mcp\src\tasks\service.rs
// original inline module name: tests

    use super::{capacity_backoff, McpTaskServiceSettings};
    use std::time::Duration;

    #[test]
    fn capacity_waits_back_off_without_exceeding_the_configured_ceiling() {
        let poll = Duration::from_secs(5);
        let ceiling = Duration::from_secs(60);
        assert_eq!(capacity_backoff(poll, ceiling, 0, "").num_seconds(), 5);
        assert_eq!(capacity_backoff(poll, ceiling, 1, "").num_seconds(), 10);
        assert_eq!(capacity_backoff(poll, ceiling, 4, "").num_seconds(), 60);
        assert_eq!(
            capacity_backoff(poll, ceiling, 0, "retry_after_ms=30000").num_seconds(),
            30
        );
        assert_eq!(
            capacity_backoff(poll, ceiling, 0, "retry_after_ms=120000").num_seconds(),
            60
        );
    }

    #[test]
    fn tracking_degradation_threshold_matches_alpha_bounds_and_default() {
        let mut settings = McpTaskServiceSettings::default();
        assert_eq!(settings.tracking_degraded_after_errors, 3);
        assert!(settings.validate().is_ok());

        settings.tracking_degraded_after_errors = 1;
        assert!(settings.validate().is_ok());
        settings.tracking_degraded_after_errors = 100;
        assert!(settings.validate().is_ok());
        settings.tracking_degraded_after_errors = 0;
        assert!(settings.validate().is_err());
        settings.tracking_degraded_after_errors = 101;
        assert!(settings.validate().is_err());
    }
