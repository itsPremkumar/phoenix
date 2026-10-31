// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\maintenance\forgetting.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn sm2_successes_space_out_and_failures_reset() {
        // The canonical SM-2 walk: 1 day, 6 days, then previous × EF.
        let state = Sm2State::default();
        let state = sm2_review(&state, 4);
        assert!((state.easiness - 2.27).abs() < 1e-9);
        assert_eq!((state.repetitions, state.interval_days), (1, 1));

        let state = sm2_review(&state, 4);
        assert!((state.easiness - 2.04).abs() < 1e-9);
        assert_eq!((state.repetitions, state.interval_days), (2, 6));

        let state = sm2_review(&state, 4);
        assert!((state.easiness - 1.81).abs() < 1e-9);
        assert_eq!(state.repetitions, 3);
        assert_eq!(state.interval_days, (6.0_f64 * 1.81).round() as i64);

        // A lapse resets the streak to a single day and clamps EF at 1.3.
        let state = sm2_review(&state, 2);
        assert!((state.easiness - 1.3).abs() < 1e-9);
        assert_eq!(state.repetitions, 0);
        assert_eq!(state.interval_days, 1);
    }

    #[test]
    fn sm2_easiness_moves_per_quality_and_never_drops_below_1_3() {
        for quality in 0..=5u32 {
            let next = sm2_review(&Sm2State::default(), quality);
            assert!(next.easiness >= 1.3);
        }
        // Best quality lifts EF by the full 0.1.
        assert!((sm2_review(&Sm2State::default(), 5).easiness - 2.6).abs() < 1e-9);
        // Worst quality would go far negative; the clamp holds at 1.3.
        assert!((sm2_review(&Sm2State::default(), 0).easiness - 1.3).abs() < 1e-9);
        // Out-of-range quality is clamped to 5, not panicked on.
        assert!((sm2_review(&Sm2State::default(), 9).easiness - 2.6).abs() < 1e-9);
    }

    #[test]
    fn sm2_due_respects_the_interval_and_fails_open() {
        let now = chrono::Utc::now();
        let state = Sm2State {
            easiness: 2.5,
            interval_days: 7,
            repetitions: 2,
        };
        let five_days_ago = (now - chrono::Duration::days(5)).to_rfc3339();
        let ten_days_ago = (now - chrono::Duration::days(10)).to_rfc3339();
        assert!(!sm2_due(&state, &five_days_ago, now));
        assert!(sm2_due(&state, &ten_days_ago, now));
        // Unparseable stamps report due: reviewing again is the safe answer.
        assert!(sm2_due(&state, "", now));
        assert!(sm2_due(&state, "recently", now));
    }

    #[test]
    fn ebbinghaus_retention_halves_per_stability() {
        let now = chrono::Utc::now();
        let seven_days_ago = (now - chrono::Duration::days(7)).to_rfc3339();
        let now_stamp = now.to_rfc3339();
        assert!((ebbinghaus_retention(7.0, &seven_days_ago, now).unwrap() - 0.5).abs() < 1e-9);
        assert!((ebbinghaus_retention(7.0, &now_stamp, now).unwrap() - 1.0).abs() < 1e-9);
        // A future reinforcement clamps to full retention.
        let future = (now + chrono::Duration::days(2)).to_rfc3339();
        assert!((ebbinghaus_retention(7.0, &future, now).unwrap() - 1.0).abs() < 1e-12);
        // Missing or invalid stamps carry no evidence of decay.
        assert_eq!(ebbinghaus_retention(7.0, "", now).unwrap(), 1.0);
        assert_eq!(
            ebbinghaus_retention(7.0, "once upon a time", now).unwrap(),
            1.0
        );
        // Zero stability forgets instantly once any age accrues.
        assert_eq!(
            ebbinghaus_retention(0.0, &seven_days_ago, now).unwrap(),
            0.0
        );
    }

    #[test]
    fn retention_between_is_monotone_in_age() {
        let now = chrono::Utc::now();
        let one_day = retention_between(7.0, now - chrono::Duration::days(1), now);
        let eight_days = retention_between(7.0, now - chrono::Duration::days(8), now);
        let sixty_days = retention_between(7.0, now - chrono::Duration::days(60), now);
        assert!(one_day > eight_days);
        assert!(eight_days > sixty_days);
        assert!((one_day - 0.5f64.powf(1.0 / 7.0)).abs() < 1e-9);
    }

    #[test]
    fn decide_partitions_the_retention_axis() {
        // Dormant: effectively gone and never accessed.
        assert_eq!(decide(0.019, 0, 0.5).action, DecayAction::Dormant);
        assert_eq!(decide(0.0, 0, 0.5).action, DecayAction::Dormant);
        // Accessed items never go dormant, however decayed.
        assert_eq!(decide(0.01, 1, 0.5).action, DecayAction::Fade);
        // Fade band: decayed but recallable.
        assert_eq!(decide(0.10, 0, 0.5).action, DecayAction::Fade);
        assert_eq!(decide(0.149, 3, 0.5).action, DecayAction::Fade);
        // Touch band: everything healthier, including the middle.
        assert_eq!(decide(0.15, 0, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(0.5, 0, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(0.9, 2, 0.5).action, DecayAction::Touch);
        assert_eq!(decide(1.0, 9, 0.5).action, DecayAction::Touch);
        // The retention is carried through clamped, and the pure call leaves
        // the record id for the sweep to fill.
        let decision = decide(0.1, 0, 0.5);
        assert!((decision.retention - 0.1).abs() < 1e-9);
        assert_eq!(decision.record_id, "");
        assert_eq!(decide(2.0, 0, 0.5).retention, 1.0);
    }
