// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-proactive\src\feedback.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn thin_data_changes_nothing() {
        let mut model = SensitivityModel::default();
        for _ in 0..(MIN_OBSERVATIONS - 1) {
            model.record(SignalKind::RunFailed, FeedbackDecision::Ignore);
        }
        assert!(!model.wants_less(SignalKind::RunFailed));
        assert_eq!(model.cooldown_multiplier(SignalKind::RunFailed), 1.0);
        assert_eq!(model.weight(SignalKind::RunFailed), 1.0);
    }

    #[test]
    fn ignores_grow_the_cooldown_and_defer() {
        let mut model = SensitivityModel::default();
        for _ in 0..8 {
            model.record(SignalKind::ToolErrorSpike, FeedbackDecision::Ignore);
        }
        assert!(model.wants_less(SignalKind::ToolErrorSpike));
        assert!(model.cooldown_multiplier(SignalKind::ToolErrorSpike) > 1.5);
        assert!(model.weight(SignalKind::ToolErrorSpike) < 1.0);
    }

    #[test]
    fn accepts_raise_the_weight() {
        let mut model = SensitivityModel::default();
        for _ in 0..8 {
            model.record(SignalKind::RunFailed, FeedbackDecision::Accept);
        }
        assert!(!model.wants_less(SignalKind::RunFailed));
        assert!(model.weight(SignalKind::RunFailed) > 1.2);
    }

    #[test]
    fn mute_is_explicit_and_obeyed() {
        let mut model = SensitivityModel::default();
        assert!(!model.is_muted(SignalKind::RunCompleted));
        model.set_muted(SignalKind::RunCompleted, true);
        assert!(model.is_muted(SignalKind::RunCompleted));
    }

    #[test]
    fn serializes_round_trip() {
        let mut model = SensitivityModel::default();
        model.record(SignalKind::RunFailed, FeedbackDecision::Accept);
        model.set_muted(SignalKind::RunCompleted, true);
        let restored = SensitivityModel::from_json(model.to_json());
        assert_eq!(
            restored.kinds.get("run_failed").map(|stats| stats.accepted),
            Some(1)
        );
        assert!(restored.is_muted(SignalKind::RunCompleted));
    }

    #[test]
    fn junk_json_is_the_default() {
        let restored = SensitivityModel::from_json(serde_json::json!("not a model"));
        assert!(restored.kinds.is_empty());
    }
