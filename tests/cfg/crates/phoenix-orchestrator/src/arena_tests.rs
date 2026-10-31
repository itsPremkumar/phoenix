// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\arena.rs
// original inline module name: tests

    use super::*;

    fn card(strategy: &str, answer: &str) -> Card {
        Card {
            strategy: strategy.to_string(),
            answer: answer.to_string(),
            score: 0.0,
            judged: false,
        }
    }

    #[test]
    fn the_best_score_wins_the_tournament() {
        let judgements = Judgements::from([
            ("a".to_string(), 0.4),
            ("b".to_string(), 0.9),
            ("c".to_string(), 0.2),
        ]);
        let tournament = run(
            "fix the parser",
            &[card("a", "first"), card("b", "second"), card("c", "third")],
            &judgements,
            &ArenaRules::default(),
        )
        .unwrap();
        assert_eq!(tournament.winner.as_deref(), Some("b"));
        assert!(tournament.complete);
        assert_eq!(tournament.matches.len(), 2);
    }

    #[test]
    fn an_unjudged_answer_cannot_win() {
        let judgements = Judgements::from([("a".to_string(), 0.9)]);
        let tournament = run(
            "task",
            &[card("a", "judged"), card("b", "unjudged")],
            &judgements,
            &ArenaRules::default(),
        )
        .unwrap();
        assert_eq!(tournament.winner.as_deref(), Some("a"));
        assert!(tournament.matches[0].reason.contains("never judged"));
    }

    #[test]
    fn a_tie_is_broken_deterministically() {
        let judgements = Judgements::from([("a".to_string(), 0.5), ("b".to_string(), 0.5)]);
        let first = run(
            "task",
            &[card("a", "one"), card("b", "two")],
            &judgements,
            &ArenaRules::default(),
        )
        .unwrap();
        let second = run(
            "task",
            &[card("b", "two"), card("a", "one")],
            &judgements,
            &ArenaRules::default(),
        )
        .unwrap();
        assert_eq!(first.winner, second.winner);
        assert!(first.matches[0].reason.contains("tie"));
    }

    #[test]
    fn a_tournament_without_cards_is_refused() {
        assert!(run("task", &[], &Judgements::new(), &ArenaRules::default()).is_err());
    }

    #[test]
    fn a_tournament_that_runs_out_of_rounds_says_it_did_not_finish() {
        let rules = ArenaRules {
            max_rounds: 1,
            ..ArenaRules::default()
        };
        let cards: Vec<Card> = (0..4)
            .map(|index| card(&format!("s{index}"), "answer"))
            .collect();
        let judgement: Judgements = cards
            .iter()
            .map(|card| (card.strategy.clone(), 0.5))
            .collect();
        let tournament = run("task", &cards, &judgement, &rules).unwrap();
        assert!(!tournament.complete);
        assert!(tournament.stop_reason.contains("round limit"));
    }
