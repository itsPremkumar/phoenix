// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\prompts.rs
// original inline module name: tests

    use super::*;

    fn prompts() -> BenchPrompts {
        BenchPrompts {
            work: "Reconcile the payroll ledger.".to_string(),
            domain_word: "finance".to_string(),
            deliverable_word: "reconciliation".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn the_propose_prompt_carries_the_dimension_and_the_surface() {
        let surface = phoenix_surface();
        let text = propose(&prompts(), "INV", &surface, 2, 1, None);
        assert!(text.contains("YOUR DIMENSION: INV"));
        assert!(text.contains("You are candidate 1 of 2"));
        assert!(text.contains("WHAT YOU CAN CHANGE"));
        assert!(text.contains("# THE WORK"));
        assert!(text.contains("Reconcile the payroll ledger."));
        assert!(text.contains("WHAT YOU DO NOT HAVE"));
        assert!(!text.contains("# WHAT CORRECTNESS MEANS"));
    }

    #[test]
    fn the_sequential_round_tells_the_proposer_it_is_editing_a_checkpoint() {
        let surface = phoenix_surface();
        let text = propose(&prompts(), "DOM", &surface, 3, 1, Some(2));
        assert!(text.contains("This is round 2"));
        assert!(text.contains("it never resets to the original harness"));
    }

    #[test]
    fn the_aggregate_prompt_states_the_budget() {
        let surface = phoenix_surface();
        let text = aggregate(&prompts(), &surface, 2, 1);
        assert!(text.contains("2 rollouts under the unmodified harness"));
        assert!(text.contains("4 candidate harnesses"));
        assert!(text.contains("NOTES FORMAT"));
    }

    #[test]
    fn the_selection_prompt_never_names_a_rubric() {
        let text = select(&prompts(), 3, "finals", "");
        assert!(text.contains("THE CANDIDATES ARE ANONYMOUS ON PURPOSE"));
        assert!(text.contains("```choice"));
        assert!(text.contains("CONFORMANCE"));
    }

    #[test]
    fn the_experience_prompt_asks_for_one_transferable_lesson() {
        let text = experience_prompt(&prompts());
        assert!(text.contains("<experience>"));
        assert!(text.contains("cue:"));
        assert!(text.contains("NO_ENTRY"));
    }

    #[test]
    fn the_tts_pack_is_selected_by_the_profile() {
        let mut profile = prompts();
        profile.prompt_pack = "tts".to_string();
        let surface = phoenix_surface();
        let text = propose(&profile, "DOM", &surface, 1, 1, None);
        assert!(text.contains("YOUR DIMENSION: DOMAIN"));
        assert!(text.contains("EDITABLE HARNESS SURFACE"));
    }

    #[test]
    fn tidy_collapses_blank_runs() {
        assert_eq!(tidy("a\n\n\n\n\nb"), "a\n\nb\n");
    }
