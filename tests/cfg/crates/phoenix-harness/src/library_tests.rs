// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\library.rs
// original inline module name: tests

    use super::*;
    use crate::surface::phoenix_surface;

    fn experience() -> Experience {
        Experience {
            cue: "when an instrument performs several sequential acts".to_string(),
            lesson: "order the terminating act last in skills/reconciliation".to_string(),
            evidence: "failed in 2/2 base rollouts".to_string(),
            confidence: "high: the contrast is in both rollouts".to_string(),
            edits: "component: skills/reconciliation/SKILL.md".to_string(),
        }
    }

    #[test]
    fn a_domain_becomes_one_directory() {
        assert_eq!(domain_dir("legal / compliance"), "legal__compliance");
        assert_eq!(domain_dir("finance"), "finance");
        assert_eq!(domain_dir("  "), "unknown");
    }

    #[test]
    fn an_incomplete_experience_is_not_stored() {
        let mut incomplete = experience();
        incomplete.evidence = String::new();
        assert!(!has_experience(&incomplete));
        assert!(has_experience(&experience()));
    }

    #[test]
    fn the_library_stores_a_tree_and_rebuilds_its_index() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path(), "legal", phoenix_surface());
        let harness = HarnessTree::from([(
            "systemprompt.md".to_string(),
            "You are Phoenix.".to_string(),
        )]);
        let stored = library
            .add(
                "task-1",
                &harness,
                "because it worked",
                "agg1",
                "run-1",
                &experience(),
            )
            .unwrap();
        assert!(stored.is_some());
        assert!(library.exists());
        let index = std::fs::read_to_string(library.index()).unwrap();
        assert!(index.contains("task-1"));
        assert!(index.contains("when an instrument performs"));
        assert_eq!(library.entries(), vec!["task-1".to_string()]);
        assert_eq!(
            library.tree_of("task-1").get("systemprompt.md").cloned(),
            Some("You are Phoenix.".to_string())
        );
    }

    #[test]
    fn an_incomplete_experience_is_not_stored_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path(), "legal", phoenix_surface());
        let mut incomplete = experience();
        incomplete.lesson = String::new();
        let stored = library
            .add("task-2", &HarnessTree::new(), "", "agg1", "", &incomplete)
            .unwrap();
        assert!(stored.is_none());
        assert!(library.entries().is_empty());
    }

    #[test]
    fn a_regression_retracts_its_entry_and_is_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path(), "legal", phoenix_surface());
        let harness = HarnessTree::from([(
            "systemprompt.md".to_string(),
            "You are Phoenix.".to_string(),
        )]);
        library
            .add("task-1", &harness, "why", "agg1", "run-1", &experience())
            .unwrap();
        let retracted = library
            .retract_regression("task-1", 0.25, 0.75)
            .unwrap();
        assert!(retracted);
        assert!(
            !library.entries().contains(&"task-1".to_string()),
            "the regressed entry is gone"
        );
        let index = std::fs::read_to_string(library.index()).unwrap();
        assert!(!index.contains("harnesses/task-1/"));
        let regressions =
            std::fs::read_to_string(library.dir().join("REGRESSIONS.md")).unwrap();
        assert!(regressions.contains("`task-1`"));
        assert!(regressions.contains("25%"));
        // An unknown task is not a regression; nothing is written for it.
        assert!(!library.retract_regression("task-never-run", 0.0, 1.0).unwrap());
    }

    #[test]
    fn the_index_orders_strong_confidence_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut library = Library::new(dir.path(), "legal", phoenix_surface());
        let harness = HarnessTree::from([(
            "systemprompt.md".to_string(),
            "You are Phoenix.".to_string(),
        )]);
        let mut low = experience();
        low.confidence = "low: a single rollout stands behind it".to_string();
        library
            .add("task-a", &harness, "why", "agg1", "", &low)
            .unwrap();
        let mut high = experience();
        high.confidence = "high: the contrast is in every run".to_string();
        library
            .add("task-b", &harness, "why", "agg1", "", &high)
            .unwrap();
        library.rebuild_index().unwrap();
        let index = std::fs::read_to_string(library.index()).unwrap();
        let first = index.find("harnesses/task-b/").unwrap();
        let second = index.find("harnesses/task-a/").unwrap();
        assert!(first < second, "the high-confidence lesson is listed first");
    }
