// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\recursion.rs
// original inline module name: tests

    use super::*;
    use crate::surface::phoenix_surface;

    #[test]
    fn a_stage_records_its_own_failure() {
        let stage = Stage {
            label: "inv1".to_string(),
            dimension: "INV".to_string(),
            tree: HarnessTree::new(),
            fell_back: true,
            error: "boom".to_string(),
            ..Default::default()
        };
        let record = stage;
        assert!(record.fell_back);
        assert_eq!(record.error, "boom");
    }

    #[test]
    fn the_similarity_of_identical_finals_is_one() {
        let surface = phoenix_surface();
        let tree = HarnessTree::from([("systemprompt.md".to_string(), "same".to_string())]);
        let finals = BTreeMap::from([
            ("agg1".to_string(), tree.clone()),
            ("agg2".to_string(), tree),
        ]);
        let diversity = tree::diversity(&finals);
        assert_eq!(diversity.n, 2);
        assert_eq!(diversity.n_distinct, 1);
        assert_eq!(diversity.mean_line_jaccard, 1.0);
        let _ = surface;
    }
