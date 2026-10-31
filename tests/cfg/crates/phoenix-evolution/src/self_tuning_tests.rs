// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\self_tuning.rs
// original inline module name: tests

    use super::*;

    fn inputs() -> TuningInputs {
        TuningInputs {
            observations: vec![
                Observation::new(0, 100, true),
                Observation::new(1, 100, true),
            ],
            candidate_path: "crates/phoenix-core/src/lib.rs".into(),
            candidate_steps: 100,
            protected_paths: vec!["crates/phoenix-identity".into()],
            canary_healthy: Some(true),
            canary_healthy_since: Some(0),
            last_change_at: None,
            audit_available: true,
            now: 1_000_000,
        }
    }

    fn policy() -> TuningPolicy {
        TuningPolicy {
            observation_window: 10,
            canary_clock_ms: 1_000,
            max_step_ratio: 1.25,
            cooldown_ms: 1_000,
        }
    }

    #[test]
    fn a_healthy_canary_and_a_small_change_is_applied() {
        let decision = decide(&policy(), &inputs());
        assert_eq!(decision.action, TuningAction::Apply);
    }

    #[test]
    fn a_protected_path_is_refused_even_when_everything_else_is_fine() {
        let mut inputs = inputs();
        inputs.candidate_path = "crates/phoenix-identity/src/lib.rs".into();
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("protected path"));
    }

    #[test]
    fn an_unseen_canary_fails_closed() {
        let mut inputs = inputs();
        inputs.canary_healthy = None;
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("cannot be seen"));
    }

    #[test]
    fn an_unwritable_audit_fails_closed() {
        let mut inputs = inputs();
        inputs.audit_available = false;
        assert_eq!(decide(&policy(), &inputs).action, TuningAction::Refuse);
    }

    #[test]
    fn the_cooldown_defers_the_change() {
        let mut inputs = inputs();
        // Halfway into the cooldown: the last change was 500 ms ago and the
        // cooldown asks for 1 000 ms of quiet.
        inputs.last_change_at = Some(999_500);
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Defer);
        assert!(decision.reason.contains("cooldown"));
    }

    #[test]
    fn the_canary_clock_defers_the_change() {
        let mut inputs = inputs();
        inputs.canary_healthy_since = Some(999_500);
        assert_eq!(decide(&policy(), &inputs).action, TuningAction::Defer);
    }

    #[test]
    fn a_candidate_that_takes_many_more_steps_is_refused() {
        let mut inputs = inputs();
        inputs.candidate_steps = 500;
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.action, TuningAction::Refuse);
        assert!(decision.reason.contains("steps"));
    }

    #[test]
    fn only_the_window_is_read() {
        let mut inputs = inputs();
        inputs.observations = (0..50).map(|i| Observation::new(i, 100, true)).collect();
        let decision = decide(&policy(), &inputs);
        assert_eq!(decision.observations_used, 10);
    }

    #[test]
    fn a_protected_path_covers_what_is_under_it() {
        assert!(path_matches("/etc", "/etc/passwd"));
        assert!(!path_matches("/etc", "/etcetera/passwd"));
    }
