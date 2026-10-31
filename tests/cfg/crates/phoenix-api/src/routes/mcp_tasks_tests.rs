// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\routes\mcp_tasks.rs
// original inline module name: tests

    use super::tracking_degraded;

    #[test]
    fn tracking_degradation_uses_the_configured_threshold() {
        assert!(!tracking_degraded(2, 3));
        assert!(tracking_degraded(3, 3));
        assert!(tracking_degraded(2, 2));
        assert!(!tracking_degraded(1, 2));
    }
