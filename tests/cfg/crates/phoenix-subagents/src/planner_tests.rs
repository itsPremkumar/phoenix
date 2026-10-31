// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\planner.rs
// original inline module name: tests

    use super::*;

    fn candidate(preset: &str, role: &str, domain: &str, strengths: &[&str], priority: u8) -> Candidate {
        Candidate {
            preset: preset.to_string(),
            role: role.to_string(),
            domain: domain.to_string(),
            strengths: strengths.iter().map(|s| s.to_string()).collect(),
            priority,
        }
    }

    fn task(index: usize, goal: &str) -> PlannedTask {
        PlannedTask {
            index,
            goal: goal.to_string(),
            requested_preset: None,
            requested_role: None,
        }
    }

    #[tokio::test]
    async fn scoring_picks_the_best_overlap_and_reports_the_words() {
        let planner = KeywordPanelPlanner;
        let candidates = vec![
            candidate("coder", "coder", "implementation code files", &["diff", "refactor"], 0),
            candidate("deep-research", "researcher", "research evidence sources", &["citations", "sources"], 0),
        ];
        let assignments = planner.assign(&[task(0, "Research the evidence for the citations rule")], &candidates);
        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].preset.as_deref(), Some("deep-research"));
        assert!(
            assignments[0].matched_words.contains(&"evidence".to_string()),
            "{:?}",
            assignments[0].matched_words
        );
        assert!(assignments[0].reason.contains("researcher"), "{:?}", assignments[0].reason);
    }

    #[tokio::test]
    async fn priority_wins_over_word_count() {
        let planner = KeywordPanelPlanner;
        let candidates = vec![
            candidate("fast-helper", "general", "code files diff", &[], 0),
            candidate("security-audit", "reviewer", "audit review", &[], 5),
        ];
        let assignments = planner.assign(&[task(0, "Audit the code")], &candidates);
        assert_eq!(assignments[0].preset.as_deref(), Some("security-audit"));
    }

    #[tokio::test]
    async fn an_unmatched_task_routes_to_nobody() {
        let planner = KeywordPanelPlanner;
        let assignments = planner.assign(
            &[task(0, "Quux the frobnicator")],
            &[candidate("coder", "coder", "code files", &["diff"], 0)],
        );
        assert_eq!(assignments[0].preset, None);
        assert!(assignments[0].reason.contains("no specialist matched"));
    }

    #[tokio::test]
    async fn an_explicit_request_wins_without_scoring() {
        let planner = KeywordPanelPlanner;
        let mut requested = task(0, "anything at all");
        requested.requested_preset = Some("planner".into());
        let assignments = planner.assign(
            &[requested],
            &[candidate("coder", "coder", "anything code", &[], 9)],
        );
        assert_eq!(assignments[0].preset.as_deref(), Some("planner"));
        assert_eq!(assignments[0].score, u64::MAX);
        assert!(assignments[0].reason.contains("requested explicitly"));
    }

    #[tokio::test]
    async fn assignments_are_deterministic() {
        let planner = KeywordPanelPlanner;
        let candidates = vec![
            candidate("a", "general", "alpha beta", &[], 1),
            candidate("b", "general", "alpha beta", &[], 1),
        ];
        let first = planner.assign(&[task(0, "alpha beta gamma")], &candidates);
        let second = planner.assign(&[task(0, "alpha beta gamma")], &candidates);
        assert_eq!(first, second, "the same input always assigns the same way");
    }
