// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\daemon\update_flow\budget.rs
// original inline module name: tests

    use std::collections::HashMap;

    use super::*;

    #[test]
    fn defaults_match_the_spec_watchdog_table() {
        let b = UpdateTimeoutBudget::default();
        assert_eq!(b.download_ms, 300_000);
        assert_eq!(b.download_attempts, 3);
        assert_eq!(b.prepare_rpc_ms, 10_000);
        // TS `UPDATE_RESTART_PREPARE_TIMEOUT_MS` parity.
        assert_eq!(b.prepare_ms, 90_000);
        assert_eq!(b.prepared_expiry_ms, 45_000);
        assert_eq!(b.worker_stop_ms, 30_000);
        assert_eq!(b.worker_stop_extension_ms, 30_000);
        assert_eq!(b.predecessor_exit_ms, 30_000);
        assert_eq!(b.activate_ms, 20_000);
        assert_eq!(b.boot_ms, 45_000);
        assert_eq!(b.restore_per_session_ms, 60_000);
        assert_eq!(b.restore_overall_ms, 300_000);
    }

    #[test]
    fn env_overrides_apply_and_unrelated_vars_are_ignored() {
        let mut vars: HashMap<String, String> = HashMap::new();
        vars.insert("PRIME_AGENT_UPDATE_DOWNLOAD_MS".into(), "2000".into());
        vars.insert("PRIME_AGENT_UPDATE_PREPARE_MS".into(), "150".into());
        vars.insert("PRIME_AGENT_UPDATE_BOOT_MS".into(), "25".into());
        vars.insert("PRIME_AGENT_UPDATE_DOWNLOAD_ATTEMPTS".into(), "1".into());
        vars.insert("PRIME_AGENT_UNRELATED_MS".into(), "99999".into());
        let lookup = |key: &str| vars.get(key).cloned();
        let b = UpdateTimeoutBudget::from_overrides(lookup);
        assert_eq!(b.download_ms, 2000);
        assert_eq!(b.download_attempts, 1);
        assert_eq!(b.prepare_ms, 150);
        assert_eq!(b.boot_ms, 25);
        // Unrelated keys never leak in.
        assert_eq!(b.prepare_rpc_ms, 10_000);
        assert_eq!(b.worker_stop_ms, 30_000);
    }

    #[test]
    fn garbage_overrides_fall_back_to_defaults() {
        let vars: HashMap<String, String> = [
            ("PRIME_AGENT_UPDATE_PREPARE_MS", "soon"),
            ("PRIME_AGENT_UPDATE_DOWNLOAD_ATTEMPTS", "many"),
            ("PRIME_AGENT_UPDATE_PREPARED_EXPIRY_MS", "-5"),
            ("PRIME_AGENT_UPDATE_ACTIVATE_MS", ""),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let lookup = |key: &str| vars.get(key).cloned();
        let b = UpdateTimeoutBudget::from_overrides(lookup);
        let d = UpdateTimeoutBudget::default();
        assert_eq!(b.prepare_ms, d.prepare_ms);
        assert_eq!(b.download_attempts, d.download_attempts);
        assert_eq!(b.prepared_expiry_ms, d.prepared_expiry_ms);
        assert_eq!(b.activate_ms, d.activate_ms);
    }
