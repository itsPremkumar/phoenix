// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\lineage.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_child_chain_carries_its_ancestry_and_shrinking_depth() {
        let root_id = RunId::new();
        let root = Lineage::root(&root_id);
        assert!(root.is_root());
        assert_eq!(root.depth, 0);
        assert_eq!(root.run_id, root.root_run_id);

        let mid_id = RunId::new();
        let mid = Lineage::child(&root, &mid_id);
        assert_eq!(mid.depth, 1);
        assert_eq!(mid.parent_run_id.as_deref(), Some(root.run_id.as_str()));
        assert_eq!(mid.ancestry, vec![root.run_id.clone()]);
        assert!(mid.descends_from(&root.run_id));

        let leaf_id = RunId::new();
        let leaf = Lineage::child(&mid, &leaf_id);
        assert_eq!(leaf.depth, 2);
        assert_eq!(leaf.ancestry, vec![root.run_id.clone(), mid.run_id.clone()]);
        assert!(leaf.descends_from(&mid.run_id));
        assert!(leaf.descends_from(&root.run_id));
        assert!(!root.descends_from(&leaf.run_id));
    }

    #[test]
    fn depth_budget_refuses_deeper_children() {
        let root = Lineage::root(&RunId::new());
        assert!(root.may_spawn_child(Some(1)).is_ok());
        let child = Lineage::child(&root, &RunId::new());
        let error = child
            .may_spawn_child(Some(1))
            .expect_err("depth 2 exceeds a budget of 1");
        assert!(error.to_string().contains("no child may spawn"), "{error}");
        assert!(child.may_spawn_child(Some(2)).is_ok());
        assert!(child.may_spawn_child(None).is_ok());
    }

    #[test]
    fn the_tracker_answers_children_and_cascades() {
        let tracker = LineageTracker::new();
        let root = RunId::new();
        let a = RunId::new();
        let b = RunId::new();
        let a1 = RunId::new();

        tracker.register(Lineage::root(&root));
        tracker.register(Lineage::child(&Lineage::root(&root), &a));
        tracker.register(Lineage::child(&Lineage::root(&root), &b));
        tracker.register(Lineage::child(
            &tracker.lineage_of(&a.to_string()).expect("a was registered"),
            &a1,
        ));
        tracker.attach_child(&root.to_string(), &a.to_string());
        tracker.attach_child(&root.to_string(), &b.to_string());
        tracker.attach_child(&a.to_string(), &a1.to_string());

        assert_eq!(tracker.live_children(&root.to_string()).len(), 2);
        let mut cascade = tracker.descendants(&root.to_string());
        cascade.sort();
        assert_eq!(cascade.len(), 3, "a, b and a1 are all reachable");
        assert_eq!(
            tracker.lineage_of(&a1.to_string()).unwrap().depth,
            2,
            "the grandchild sits two levels down"
        );

        tracker.detach(&a1.to_string());
        assert!(tracker.live_children(&a.to_string()).is_empty());
        assert!(!tracker
            .descendants(&root.to_string())
            .iter()
            .any(|entry| *entry == a1.to_string()));
        assert_eq!(tracker.len(), 3);
    }

    #[test]
    fn detached_trees_are_empty_again() {
        let tracker = LineageTracker::new();
        assert!(tracker.is_empty());
        let run = RunId::new();
        tracker.register(Lineage::root(&run));
        assert_eq!(tracker.len(), 1);
        tracker.detach(&run.to_string());
        assert!(tracker.is_empty());
        assert!(tracker.lineage_of(&run.to_string()).is_none());
    }

    #[test]
    fn reconstruction_restores_a_stored_position() {
        let run = RunId::new();
        let rebuilt = Lineage::reconstruct(&run, Some("parent-x"), "root-x", vec!["root-x".into()], 1);
        assert!(rebuilt.descends_from("parent-x"));
        assert!(rebuilt.descends_from("root-x"));
        assert!(!rebuilt.is_root());
    }
