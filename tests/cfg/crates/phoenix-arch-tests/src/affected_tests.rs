// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-arch-tests\src\affected.rs
// original inline module name: tests

    use super::*;

    fn planner() -> Planner {
        let mut planner = Planner::default();
        planner.packages.extend([
            "phoenix-core".to_string(),
            "phoenix-tools".to_string(),
            "phoenix-agent".to_string(),
        ]);
        planner.dependents.insert(
            "phoenix-core".to_string(),
            BTreeSet::from(["phoenix-tools".to_string(), "phoenix-agent".to_string()]),
        );
        planner
    }

    #[test]
    fn a_change_inside_a_crate_selects_that_crate_and_its_dependents() {
        let plan = plan(&planner(), &["crates/phoenix-core/src/lib.rs".to_string()]);
        assert!(plan.packages.contains("phoenix-core"));
        assert!(plan.packages.contains("phoenix-tools"));
        assert!(plan.packages.contains("phoenix-agent"));
        assert!(plan.is_actionable());
    }

    #[test]
    fn a_workspace_manifest_change_widens_to_everything() {
        let plan = plan(&planner(), &["Cargo.toml".to_string()]);
        assert!(plan.exhaustive);
        assert_eq!(plan.packages.len(), 3);
        assert!(plan.is_actionable());
    }

    #[test]
    fn an_unclassified_path_is_reported_and_makes_the_plan_unactionable() {
        let plan = plan(&planner(), &["somewhere/unknown/file.txt".to_string()]);
        assert!(!plan.is_actionable());
        assert!(plan.unclassified.contains("somewhere/unknown/file.txt"));
    }

    #[test]
    fn documentation_changes_are_not_a_failure() {
        let plan = plan(&planner(), &["docs/README.md".to_string()]);
        assert!(plan.is_actionable());
        assert!(plan.packages.is_empty());
    }

    #[test]
    fn a_crate_manifest_change_selects_that_crate() {
        let plan = plan(&planner(), &["crates/phoenix-core/Cargo.toml".to_string()]);
        assert!(plan.packages.contains("phoenix-core"));
    }
