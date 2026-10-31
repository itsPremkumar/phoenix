// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-office\src\signal.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_signal_round_trips_through_markdown() {
        let mut signal = Signal::new("sig-1", "The release notes are missing", "2026-10-20");
        signal.detail = "The release went out without them.".to_string();
        signal.immediacy = SignalImmediacy::Prompt;
        signal.obligation_type = ObligationType::FollowUp;
        signal.source = Some("thread-7".to_string());

        let parsed = Signal::parse(&signal.to_markdown()).unwrap();
        assert_eq!(parsed.subject, "The release notes are missing");
        assert_eq!(parsed.immediacy, SignalImmediacy::Prompt);
        assert_eq!(parsed.obligation_type, ObligationType::FollowUp);
        assert_eq!(parsed.source.as_deref(), Some("thread-7"));
        assert!(parsed.detail.contains("without them"));
    }

    #[test]
    fn only_realtime_and_prompt_signals_are_urgent() {
        let mut signal = Signal::new("sig-1", "x", "2026-10-20");
        signal.immediacy = SignalImmediacy::Batch;
        assert!(!signal.is_urgent());
        signal.immediacy = SignalImmediacy::Prompt;
        assert!(signal.is_urgent());
        signal.immediacy = SignalImmediacy::Realtime;
        assert!(signal.is_urgent());
    }

    #[test]
    fn an_unknown_immediacy_falls_back_to_batch() {
        let document = "---\nsubject: X\nimmediacy: shouting\n---\nbody\n";
        let signal = Signal::parse(document).unwrap();
        assert_eq!(signal.immediacy, SignalImmediacy::Batch);
    }
