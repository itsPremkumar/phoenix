// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-proactive\src\policy.rs
// original inline module name: tests

    use super::*;
    use crate::feedback::SensitivityModel;
    use chrono::TimeZone;

    fn config() -> ProactiveConfig {
        ProactiveConfig {
            enabled: true,
            tick_seconds: 20,
            min_gap_minutes: 45,
            max_items_per_day: 4,
            quiet_start: Some("22:00".into()),
            quiet_end: Some("08:00".into()),
            autonomous_mode: phoenix_config::AutonomousMode::ReversibleOnly,
            autonomous_daily_cap: 8,
            judgment: phoenix_config::JudgmentMode::Heuristic,
            brief_enabled: true,
            brief_times: vec!["09:00".into()],
            item_ttl_hours: 72,
            severity_floor: Severity::Notable,
            dedup_window_minutes: 240,
            muted_kinds: Vec::new(),
        }
    }

    fn signal(severity: Severity) -> Signal {
        let mut signal = Signal::new(SignalKind::RunFailed, "run-failed:abc", "a run failed");
        signal.severity = severity;
        signal
    }

    fn at(hour: u32, minute: u32) -> chrono::DateTime<chrono::Local> {
        chrono::Local
            .with_ymd_and_local(2026, 10, 25, hour, minute, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn quiet_hours_cross_midnight() {
        let gate = GatePolicy::new(&config(), &SensitivityModel::default(), false);
        assert!(gate.in_quiet_hours(at(23, 30)));
        assert!(gate.in_quiet_hours(at(3, 0)));
        assert!(gate.in_quiet_hours(at(7, 59)));
        assert!(!gate.in_quiet_hours(at(8, 0)));
        assert!(!gate.in_quiet_hours(at(21, 59)));
    }

    #[test]
    fn quiet_hours_empty_means_never() {
        let mut cfg = config();
        cfg.quiet_start = None;
        cfg.quiet_end = None;
        let gate = GatePolicy::new(&cfg, &SensitivityModel::default(), false);
        assert!(!gate.in_quiet_hours(at(2, 0)));
    }

    #[test]
    fn notable_signal_admits_during_the_day() {
        let gate = GatePolicy::new(&config(), &SensitivityModel::default(), false);
        let decision = gate.decide(&signal(Severity::Notable), at(14, 0), 0, None, &[], &[]);
        assert_eq!(decision.outcome, GateOutcome::Admit);
    }

    #[test]
    fn info_signal_defers_to_the_floor() {
        let gate = GatePolicy::new(&config(), &SensitivityModel::default(), false);
        let decision = gate.decide(&signal(Severity::Info), at(14, 0), 0, None, &[], &[]);
        assert_eq!(
            decision.outcome,
            GateOutcome::Defer(DeferralReason::BelowFloor)
        );
    }

    #[test]
    fn urgent_signal_bypasses_quiet_hours_but_nothing_else() {
        let gate = GatePolicy::new(&config(), &SensitivityModel::default(), false);
        let decision = gate.decide(&signal(Severity::Urgent), at(3, 0), 0, None, &[], &[]);
        assert_eq!(decision.outcome, GateOutcome::Admit);

        let capped = gate.decide(&signal(Severity::Urgent), at(3, 0), 4, None, &[], &[]);
        assert_eq!(capped.outcome, GateOutcome::Defer(DeferralReason::DailyCap));
    }

    #[test]
    fn min_gap_defers() {
        let gate = GatePolicy::new(&config(), &SensitivityModel::default(), false);
        let last = at(13, 30).to_utc();
        let decision = gate.decide(
            &signal(Severity::Notable),
            at(14, 0),
            1,
            Some(last),
            &[],
            &[],
        );
        assert_eq!(decision.outcome, GateOutcome::Defer(DeferralReason::MinGap));
    }

    #[test]
    fn duplicate_pending_defers_and_duplicate_recent_drops() {
        let gate = GatePolicy::new(&config(), &SensitivityModel::default(), false);
        let pending = gate.decide(
            &signal(Severity::Notable),
            at(14, 0),
            1,
            None,
            &["run-failed:abc".to_string()],
            &[],
        );
        assert_eq!(
            pending.outcome,
            GateOutcome::Defer(DeferralReason::DuplicatePending)
        );

        let recent = gate.decide(
            &signal(Severity::Notable),
            at(14, 0),
            1,
            None,
            &[],
            &[(
                "run-failed:abc".to_string(),
                at(13, 0).to_utc(),
            )],
        );
        assert_eq!(recent.outcome, GateOutcome::Drop(DropReason::DuplicateRecent));
    }

    #[test]
    fn paused_drops_everything() {
        let gate = GatePolicy::new(&config(), &SensitivityModel::default(), true);
        let decision = gate.decide(&signal(Severity::Urgent), at(14, 0), 0, None, &[], &[]);
        assert_eq!(decision.outcome, GateOutcome::Drop(DropReason::Paused));
    }

    #[test]
    fn muted_kind_drops_even_urgent() {
        let mut sensitivity = SensitivityModel::default();
        sensitivity.set_muted(SignalKind::RunCompleted, true);
        let gate = GatePolicy::new(&config(), &sensitivity, false);
        let mut loud = Signal::new(SignalKind::RunCompleted, "run-done", "done");
        loud.severity = Severity::Urgent;
        let decision = gate.decide(&loud, at(14, 0), 0, None, &[], &[]);
        assert_eq!(decision.outcome, GateOutcome::Drop(DropReason::Muted));
    }

    #[test]
    fn hhmm_parse_refuses_junk() {
        assert_eq!(parse_hhmm("22:00"), Some(22 * 60));
        assert_eq!(parse_hhmm("0:00"), Some(0));
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("ab:cd"), None);
        assert_eq!(parse_hhmm("9"), None);
    }
