// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\candidate.rs
// original inline module name: tests

    use super::*;

    fn candidate(id: &str, iteration: usize, composite: f64) -> Candidate {
        let mut candidate =
            Candidate::proposed(id, "exp-1", iteration, TargetKind::Skill, "release", "body");
        candidate.composite = Some(composite);
        candidate.state = CandidateState::Evaluated;
        candidate
    }

    #[test]
    fn the_best_candidate_wins() {
        let candidates = vec![
            candidate("a", 0, 0.4),
            candidate("b", 1, 0.9),
            candidate("c", 2, 0.6),
        ];
        assert_eq!(select_best(&candidates).unwrap().id, "b");
    }

    #[test]
    fn a_rejected_candidate_never_wins() {
        let mut rejected = candidate("a", 0, 0.99);
        rejected.state = CandidateState::Rejected;
        let candidates = vec![rejected, candidate("b", 1, 0.5)];
        assert_eq!(select_best(&candidates).unwrap().id, "b");
    }

    #[test]
    fn a_candidate_that_failed_a_constraint_never_wins() {
        let mut invalid = candidate("a", 0, 0.99);
        invalid.constraints.push(ConstraintResult {
            passed: false,
            constraint_name: "size_limit".into(),
            message: "too big".into(),
            details: None,
        });
        let candidates = vec![invalid, candidate("b", 1, 0.5)];
        assert_eq!(select_best(&candidates).unwrap().id, "b");
    }

    #[test]
    fn a_tie_keeps_the_earlier_candidate() {
        let candidates = vec![candidate("a", 0, 0.5), candidate("b", 1, 0.5)];
        assert_eq!(select_best(&candidates).unwrap().id, "a");
    }

    #[test]
    fn the_pareto_front_keeps_candidates_that_are_good_on_different_objectives() {
        let mut strong_correctness = candidate("a", 0, 0.0);
        strong_correctness.score = Some(FitnessScore {
            correctness: 1.0,
            procedure_following: 0.2,
            conciseness: 0.2,
            length_penalty: 0.0,
            feedback: String::new(),
        });
        let mut strong_conciseness = candidate("b", 1, 0.0);
        strong_conciseness.score = Some(FitnessScore {
            correctness: 0.2,
            procedure_following: 0.2,
            conciseness: 1.0,
            length_penalty: 0.0,
            feedback: String::new(),
        });
        let population = [strong_correctness, strong_conciseness];
        let front = pareto_front(&population);
        assert_eq!(front.len(), 2);
    }

    #[test]
    fn a_dominated_candidate_is_not_on_the_front() {
        let mut good = candidate("a", 0, 0.0);
        good.score = Some(FitnessScore {
            correctness: 1.0,
            procedure_following: 1.0,
            conciseness: 1.0,
            length_penalty: 0.0,
            feedback: String::new(),
        });
        let mut dominated = candidate("b", 1, 0.0);
        dominated.score = Some(FitnessScore {
            correctness: 0.1,
            procedure_following: 0.1,
            conciseness: 0.1,
            length_penalty: 0.0,
            feedback: String::new(),
        });
        let population = [good, dominated];
        let front = pareto_front(&population);
        assert_eq!(front.len(), 1);
        assert_eq!(front[0].id, "a");
    }
