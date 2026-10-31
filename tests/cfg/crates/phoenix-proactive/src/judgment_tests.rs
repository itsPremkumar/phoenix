// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-proactive\src\judgment.rs
// original inline module name: tests

    use super::*;

    fn signal(kind: SignalKind) -> Signal {
        let mut signal = Signal::new(kind, "sig:test", "something happened");
        signal.detail = "the longer account".into();
        signal
    }

    #[test]
    fn approval_waiting_asks() {
        let judgment = HeuristicJudge::judge(&signal(SignalKind::ApprovalWaiting), &SensitivityModel::default(), 0);
        assert_eq!(judgment.verdict, Verdict::Ask);
        assert_eq!(judgment.judged_by, Judge::Heuristic);
    }

    #[test]
    fn repeated_failure_escalates_to_ask() {
        let once = HeuristicJudge::judge(&signal(SignalKind::RunFailed), &SensitivityModel::default(), 1);
        assert_eq!(once.verdict, Verdict::Suggest);
        let thrice = HeuristicJudge::judge(&signal(SignalKind::RunFailed), &SensitivityModel::default(), 3);
        assert_eq!(thrice.verdict, Verdict::Ask);
    }

    #[test]
    fn completed_run_is_a_note() {
        let judgment = HeuristicJudge::judge(&signal(SignalKind::RunCompleted), &SensitivityModel::default(), 0);
        assert_eq!(judgment.verdict, Verdict::Note);
        assert_eq!(judgment.severity, Severity::Info);
    }

    #[test]
    fn trusted_kind_raises_notes_to_suggestions() {
        let mut sensitivity = SensitivityModel::default();
        for _ in 0..8 {
            sensitivity.record(SignalKind::RunCompleted, FeedbackDecision::Accept);
        }
        let judgment = HeuristicJudge::judge(&signal(SignalKind::RunCompleted), &sensitivity, 0);
        assert_eq!(judgment.verdict, Verdict::Suggest);
    }

    #[test]
    fn model_verdict_is_clamped() {
        let reply = serde_json::json!({
            "verdict": "act",
            "severity": "urgent",
            "title": "from the model",
            "body": "b",
            "rationale": "r",
            "proposals": [
                {"kind": "write_memory", "label": "remember", "tier": "irreversible", "args": {}}
            ]
