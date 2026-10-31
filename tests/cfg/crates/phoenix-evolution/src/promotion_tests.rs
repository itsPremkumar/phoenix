// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\promotion.rs
// original inline module name: tests

    use super::*;
    use crate::config::TargetKind;
    use crate::constraints::ConstraintResult;

    fn candidate() -> Candidate {
        let mut candidate =
            Candidate::proposed("cand-1", "exp-1", 0, TargetKind::Skill, "release", "body");
        candidate.constraints.push(ConstraintResult {
            passed: true,
            constraint_name: "size_limit".into(),
            message: "ok".into(),
            details: None,
        });
        candidate
    }

    #[test]
    fn a_candidate_that_fails_a_constraint_is_not_promoted() {
        let gate = PromotionGate::new(EvolutionConfig::default());
        let mut candidate = candidate();
        candidate.constraints.push(ConstraintResult {
            passed: false,
            constraint_name: "security_policy".into(),
            message: "bad".into(),
            details: None,
        });
        let decision = gate.evaluate(&candidate, 0.5, 0.9);
        assert!(!decision.approved);
        assert!(decision.reason.contains("security_policy"));
    }

    #[test]
    fn a_regressing_candidate_is_not_promoted() {
        let gate = PromotionGate::new(EvolutionConfig::default());
        let decision = gate.evaluate(&candidate(), 0.8, 0.5);
        assert!(!decision.approved);
        assert!(decision.reason.contains("regressed"));
    }

    #[test]
    fn a_candidate_that_does_not_improve_is_not_promoted() {
        let gate = PromotionGate::new(EvolutionConfig::default());
        let decision = gate.evaluate(&candidate(), 0.5, 0.5);
        assert!(!decision.approved);
        assert!(decision
            .reason
            .contains("does not meet the required minimum"));
    }

    #[test]
    fn an_improving_candidate_still_needs_approval_by_default() {
        let gate = PromotionGate::new(EvolutionConfig::default());
        let decision = gate.evaluate(&candidate(), 0.5, 0.8);
        assert!(decision.approved);
        assert!(decision.requires_approval);
    }

    #[test]
    fn a_minimum_improvement_can_be_required() {
        let gate = PromotionGate::new(EvolutionConfig {
            min_improvement: 0.2,
            ..Default::default()
        });
        assert!(!gate.evaluate(&candidate(), 0.5, 0.6).approved);
        assert!(gate.evaluate(&candidate(), 0.5, 0.8).approved);
    }

    #[test]
    fn automatic_promotion_is_refused_for_a_skill() {
        let gate = PromotionGate::new(EvolutionConfig {
            require_approval: false,
            ..Default::default()
        });
        assert!(gate.allows_automatic_promotion(&candidate()).is_err());
    }

    #[test]
    fn automatic_promotion_is_allowed_for_a_tool_description() {
        let gate = PromotionGate::new(EvolutionConfig {
            require_approval: false,
            ..Default::default()
        });
        let mut candidate = candidate();
        candidate.target_kind = TargetKind::ToolDescription;
        assert!(gate.allows_automatic_promotion(&candidate).unwrap());
    }

    #[test]
    fn a_rollback_restores_an_earlier_version_without_deleting_history() {
        let mut manager = RollbackManager::new();
        manager.record("v1", "t1");
        manager.record("v2", "t2");
        manager.promote(2).unwrap();
        assert_eq!(manager.live().unwrap().body, "v2");

        let restored = manager.rollback(1).unwrap();
        assert_eq!(restored.body, "v1");
        assert_eq!(manager.live().unwrap().body, "v1");
        // The history is intact.
        assert_eq!(manager.versions().len(), 2);
    }

    #[test]
    fn rolling_back_to_a_missing_version_is_refused() {
        let mut manager = RollbackManager::new();
        assert!(manager.rollback(9).is_err());
    }
