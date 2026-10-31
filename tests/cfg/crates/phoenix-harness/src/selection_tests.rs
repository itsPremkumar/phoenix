// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\selection.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_anonymous_ids_are_ordered() {
        assert_eq!(anon_id(0), "A");
        assert_eq!(anon_id(25), "Z");
        assert_eq!(anon_id(26), "AA");
        assert_eq!(anon_id(51), "AZ");
        assert_eq!(anon_id(52), "BA");
    }

    #[test]
    fn the_screen_rejects_what_a_regex_can_see() {
        assert_eq!(
            screen_deliverable("a", "   "),
            Some("empty".to_string()),
            "an empty deliverable is screened"
        );
        assert!(
            screen_deliverable("a", "short").is_some(),
            "a deliverable under the floor is screened"
        );
        let placeholders = (0..10)
            .map(|index| format!("row {index}: TODO confirm"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            screen_deliverable("a", &placeholders)
                .map(|gate| gate.contains("placeholders"))
                .unwrap_or(false),
            "a placeholder-heavy deliverable is screened: {:?}",
            screen_deliverable("a", &placeholders)
        );
        let solid = "# Review\n\n## Coverage\nEvery requested section is present and every \
             finding is grounded in the source material the work was done against.\n\n\
             ## Findings\nNone. The deliverable is complete, consistent and finishes every \
             section the request named, with values delivered as values.\n";
        assert_eq!(screen_deliverable("a", solid), None,);
    }

    #[test]
    fn the_id_assignment_is_stable_for_the_same_inputs() {
        let labels = vec!["agg1".to_string(), "agg2".to_string(), "agg3".to_string()];
        let first = assign_ids(&labels, "task-1", 3, "agg");
        let second = assign_ids(&labels, "task-1", 3, "agg");
        assert_eq!(first, second);
        assert_eq!(first.len(), 3);
        let other = assign_ids(&labels, "task-2", 3, "agg");
        assert_ne!(first, other);
    }

    #[test]
    fn the_choice_block_is_parsed() {
        assert_eq!(
            parse_choice("reasoning\n```choice\nB\n```").as_deref(),
            Some("B")
        );
        assert_eq!(parse_choice("```choice\nZ\n```").as_deref(), Some("Z"));
        assert!(parse_choice("no block").is_none());
    }

    #[test]
    fn the_experience_block_needs_all_three_fields() {
        let complete =
            "<experience>\ncue: c\nlesson: l\nevidence: e\nconfidence: high\n</experience>";
        let parsed = parse_experience(complete).unwrap();
        assert_eq!(parsed.cue, "c");
        assert_eq!(parsed.lesson, "l");
        let incomplete = "<experience>\ncue: c\nlesson: l\n</experience>";
        assert!(parse_experience(incomplete).is_none());
    }

    #[test]
    fn the_pool_holds_exactly_the_k_finals() {
        let mut rollouts = BTreeMap::new();
        for label in ["base1", "inv1", "dom1", "agg1", "agg2"] {
            rollouts.insert(
                label.to_string(),
                RunView {
                    label: label.to_string(),
                    run_id: label.to_string(),
                    run_dir: PathBuf::from("/tmp"),
                    ok: true,
                    delivered: true,
                    cost_usd: 0.0,
                    wall_s: 0.0,
                    error: String::new(),
                },
            );
        }
        let pool = selection_pool("agg", 2, &rollouts);
        assert_eq!(
            pool.keys().cloned().collect::<Vec<_>>(),
            vec!["agg1".to_string(), "agg2".to_string()]
        );
