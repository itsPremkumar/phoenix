// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\coordination\memory_os.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_coordinator_reads_the_config() {
        let mut config = phoenix_config::CognitionConfig::default();
        let os = MemoryOs::from_config(&config);
        assert!(os.enabled);
        config.enabled = false;
        let os = MemoryOs::from_config(&config);
        assert!(!os.enabled, "the master switch gates the OS too");
    }

    #[test]
    fn the_default_residency_is_empty() {
        let residency = Residency::default();
        assert_eq!(residency.promoted, 0);
        assert_eq!(residency.spilled, 0);
        assert_eq!(residency.working_bytes, 0);
        assert_eq!(residency.sensory_waiting, 0);
        assert_eq!(residency.sensory_dropped, 0);
    }
