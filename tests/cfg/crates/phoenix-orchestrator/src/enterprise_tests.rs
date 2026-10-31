// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\enterprise.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_chains_end_at_the_ceo() {
        assert!(hierarchy_sane());
        assert!(Chief::Cto.reports_to() == Some(Chief::Ceo));
        assert!(Chief::Ceo.reports_to().is_none());
        assert!(Chief::Ceo.may_act_alone());
        assert!(!Chief::Cto.may_act_alone());
    }

    #[test]
    fn a_acyclic_dag_is_fine_and_a_cycle_is_a_deadlock() {
        let tasks: Vec<String> = ["a", "b", "c"].into_iter().map(str::to_string).collect();
        let edges = vec![
            Depends {
                from: "a".into(),
                to: "b".into(),
            },
            Depends {
                from: "b".into(),
                to: "c".into(),
            },
        ];
        assert!(!dag_has_cycle(&tasks, &edges));
        let edges = vec![
            Depends {
                from: "a".into(),
                to: "b".into(),
            },
            Depends {
                from: "b".into(),
                to: "c".into(),
            },
            Depends {
                from: "c".into(),
                to: "a".into(),
            },
        ];
        assert!(dag_has_cycle(&tasks, &edges));
        let edges = vec![Depends {
            from: "a".into(),
            to: "a".into(),
        }];
        assert!(dag_has_cycle(&tasks, &edges));
    }

    #[test]
    fn an_rfc_is_decided_by_counting() {
        let mut rfc = Rfc {
            id: "r1".into(),
            title: "the boundary".into(),
            body: "ship it".into(),
            votes: Default::default(),
            quorum: 2,
        };
        assert!(matches!(
            rfc_decision(&rfc),
            RfcVerdict::Open { yes: 0, no: 0 }
        ));
        rfc.votes.insert("ceo".into(), RfcVote::Yes);
        rfc.votes.insert("cto".into(), RfcVote::No("later".into()));
        assert!(matches!(rfc_decision(&rfc), RfcVerdict::Rejected { .. }));
        rfc.votes.insert("cfo".into(), RfcVote::Yes);
        assert!(matches!(
            rfc_decision(&rfc),
            RfcVerdict::Accepted { yes: 2, no: 1 }
        ));
    }

    #[test]
    fn a_blackboard_needs_more_than_one_voice() {
        let notes = vec![BlackboardNote {
            id: "n1".into(),
            author: "a".into(),
            note: "go".into(),
            at: 0,
        }];
        assert!(!blackboard_consensus(&notes, 2));
        let notes = vec![
            BlackboardNote {
                id: "n1".into(),
                author: "a".into(),
                note: "go".into(),
                at: 0,
            },
            BlackboardNote {
                id: "n2".into(),
                author: "b".into(),
                note: "go".into(),
                at: 1,
            },
        ];
        assert!(blackboard_consensus(&notes, 2));
    }

    #[test]
    fn the_treasury_breaks_before_it_breaks() {
        let mut treasury = Treasury::default();
        assert!(treasury.draw(50_000, 0).granted());
        // The breaker trips before the window is fully drawn.
        let mut thought = false;
        for second in 1..100 {
            if !treasury.draw(50_000, second).granted() {
                thought = true;
                break;
            }
        }
        assert!(thought, "the breaker never tripped");
        // Nothing may be drawn while the breaker is tripped.
        assert_eq!(treasury.draw(1, 3_000), DrawOutcome::BreakerTripped);
        // After the window, the breaker resets.
        assert!(treasury.draw(10_000, 10_000_000).granted());
