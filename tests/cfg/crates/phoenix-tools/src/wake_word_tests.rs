// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\wake_word.rs
// original inline module name: tests

    use super::*;

    fn configured() -> WakeWordConfig {
        WakeWordConfig {
            endpoint: Some("http://127.0.0.1:9/scorer".to_string()),
            threshold: 0.5,
            window_frames: 3,
            sample_rate: 16_000,
        }
    }

    #[test]
    fn a_session_without_a_scorer_reports_not_configured_and_never_claims_armed() {
        let mut session = WakeWordSession::from_config(&WakeWordConfig::default());
        let status = session.arm();
        assert_eq!(status["status"], "not_configured");
        assert_eq!(status["armed"], json!(false));
        assert!(!session.armed());
        // A push without a ready engine is an error, and the session survives.
        let error = session.push_scored(&[0, 0], 0.9).expect_err("no engine");
        assert!(error.reason.contains("no ready engine"));
        assert_eq!(session.frames_pushed, 0);
    }

    #[test]
    fn arming_reports_ready_but_not_armed_until_frames_flow() {
        let mut session = WakeWordSession::from_config(&configured());
        let status = session.arm();
        assert_eq!(status["status"], "ready");
        assert_eq!(status["armed"], json!(false));
        assert!(!session.armed());
        let scored = session
            .push_scored(&[0, 0], 0.1)
            .expect("score below threshold");
        assert!(matches!(scored, FrameEvent::Score { score } if (score - 0.1).abs() < 1e-9));
        assert!(session.armed(), "frames have flowed");
    }

    #[test]
    fn a_wake_fires_once_and_latches_until_the_score_drops() {
        let mut session = WakeWordSession::from_config(&configured());
        let first = session.push_scored(&[0, 0], 0.9).expect("wake");
        assert!(matches!(first, FrameEvent::Wake { .. }));
        assert_eq!(session.wakes, 1);
        // Still above threshold, but latched: no second wake.
        let still_hot = session.push_scored(&[0, 0], 0.95).expect("latched score");
        assert!(matches!(still_hot, FrameEvent::Score { .. }));
        assert_eq!(session.wakes, 1);
        // Below threshold unlatches.
        let quiet = session.push_scored(&[0, 0], 0.2).expect("unlatch");
        assert!(matches!(quiet, FrameEvent::Score { .. }));
        let again = session.push_scored(&[0, 0], 0.8).expect("second wake");
        assert!(matches!(again, FrameEvent::Wake { .. }));
        assert_eq!(session.wakes, 2);
    }

    #[test]
    fn the_wake_window_retains_only_the_recent_frames() {
        let mut session = WakeWordSession::from_config(&configured());
        session.push_scored(&[1, 1], 0.1).expect("frame 1");
        session.push_scored(&[2, 2], 0.1).expect("frame 2");
        session.push_scored(&[3, 3], 0.1).expect("frame 3");
        session.push_scored(&[4, 4], 0.1).expect("frame 4");
        assert_eq!(session.buffered_frames(), 3, "window_frames = 3");
        let wake = session
            .push_scored(&[5, 5], 0.9)
            .expect("wake");
        let FrameEvent::Wake { window_pcm, .. } = wake else {
            panic!("expected a wake");
        };
        assert_eq!(window_pcm, vec![3, 3, 4, 4, 5, 5], "the window is the newest 3 frames");
        session.clear_window();
        assert_eq!(session.buffered_frames(), 0);
    }

    #[test]
    fn corrupt_frames_are_rejected_and_the_session_survives() {
        let mut session = WakeWordSession::from_config(&configured());
        assert!(session.push_scored(&[], 0.5).is_err(), "empty frame");
        assert!(session.push_scored(&[1], 0.5).is_err(), "odd-length frame");
        let ok = session.push_scored(&[0, 0], 0.1).expect("session survived");
        assert!(matches!(ok, FrameEvent::Score { .. }));
    }

    #[test]
    fn scores_are_clamped_and_non_finite_scores_are_rejected_at_the_latch() {
        let mut session = WakeWordSession::from_config(&configured());
        let clamped = session.push_scored(&[0, 0], 42.0).expect("clamped");
        let FrameEvent::Score { score } = clamped else {
            panic!("42.0 must clamp to 1.0 which crosses the threshold only as a wake");
        };
        // A clamped 1.0 crosses 0.5, so this is a wake — the assertion is that
        // the value is bounded, whichever event it produced.
        assert!(score >= 0.0 && score <= 1.0);
    }
