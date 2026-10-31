// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\apex.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn an_emergency_stop_stops_everything() {
        let contract = AutonomyContract::default();
        let cycle = decide(
            &contract,
            true,
            &[],
            &[DecisionCandidate {
                action: "record".into(),
                subject: "s".into(),
                rationale: "nothing".into(),
                approved: false,
            }],
        );
        assert!(!cycle.ran);
        assert!(cycle.decisions.is_empty());
        assert_eq!(cycle.refusals, vec![Refusal::EmergencyStop]);
    }

    #[test]
    fn a_terminal_subject_is_refused_but_the_cycle_runs_on() {
        let contract = AutonomyContract::default();
        let subjects = vec![SubjectState {
            id: "t".into(),
            state: "cancelled".into(),
        }];
        let candidates = vec![
            DecisionCandidate {
                action: "record".into(),
                subject: "t".into(),
                rationale: "nothing".into(),
                approved: false,
            },
            DecisionCandidate {
                action: "record".into(),
                subject: "alive".into(),
                rationale: "nothing".into(),
                approved: false,
            },
        ];
        let cycle = decide(&contract, false, &subjects, &candidates);
        assert_eq!(cycle.decisions.len(), 1);
        assert!(matches!(
            cycle.refusals.first(),
            Some(Refusal::TerminalState { .. })
        ));
    }

    #[test]
    fn an_action_that_is_not_on_the_allowlist_is_refused() {
        let contract = AutonomyContract::default();
        let cycle = decide(
            &contract,
            false,
            &[],
            &[DecisionCandidate {
                action: "delete_everything".into(),
                subject: "s".into(),
                rationale: "nothing".into(),
                approved: false,
            }],
        );
        assert!(cycle.decisions.is_empty());
        assert!(matches!(
            cycle.refusals.first(),
            Some(Refusal::NotAllowed { .. })
        ));
    }

    #[test]
    fn an_action_that_needs_an_approval_waits() {
        let mut contract = AutonomyContract::default();
        contract.require_approval.insert("delegate".into());
        let cycle = decide(
            &contract,
            false,
            &[],
            &[DecisionCandidate {
                action: "delegate".into(),
                subject: "s".into(),
                rationale: "nothing".into(),
                approved: false,
            }],
        );
        assert!(cycle.decisions[0].awaiting_approval);
        assert!(matches!(
            cycle.refusals.first(),
            Some(Refusal::ApprovalRequired { .. })
        ));
    }

    #[test]
    fn the_cycle_is_bounded() {
        let contract = AutonomyContract {
            max_decisions_per_cycle: 2,
            ..AutonomyContract::default()
        };
        let candidates: Vec<DecisionCandidate> = (0..5)
            .map(|index| DecisionCandidate {
                action: "record".into(),
                subject: format!("s{index}"),
                rationale: "nothing".into(),
                approved: false,
            })
            .collect();
        let cycle = decide(&contract, false, &[], &candidates);
        assert_eq!(cycle.decisions.len(), 2);
        assert!(matches!(
            cycle.refusals.last(),
            Some(Refusal::BudgetExhausted { .. })
        ));
