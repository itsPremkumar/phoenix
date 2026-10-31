// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-arch-tests\src\composition.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_file_with_comments_and_blanks_counts_only_its_code() {
        let directory = tempfile::TempDir::new().unwrap();
        let path = directory.path().join("sample.rs");
        std::fs::write(
            &path,
            "// a comment\n\nfn one() {}\n/* a\n   block */\nfn two() {}\n",
        )
        .unwrap();
        assert_eq!(count_source_lines(&path), 2);
    }

    #[test]
    fn a_crate_over_its_budget_is_reported() {
        let budget = CompositionBudget {
            budgets: BTreeMap::from([("phoenix-core".to_string(), 10u64)]),
        };
        let measured = BTreeMap::from([("phoenix-core".to_string(), 20u64)]);
        let found = findings(&budget, &measured);
        assert_eq!(found.len(), 1);
        assert!(found[0].is_over());
    }

    #[test]
    fn a_crate_without_a_budget_is_not_a_finding() {
        let budget = CompositionBudget::default();
        let measured = BTreeMap::from([("phoenix-new".to_string(), 20u64)]);
        assert!(findings(&budget, &measured).is_empty());
    }
