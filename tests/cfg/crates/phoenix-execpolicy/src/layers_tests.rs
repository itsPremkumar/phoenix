// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-execpolicy\src\layers.rs
// original inline module name: tests

    use super::*;

    use crate::decision::Decision;

    #[test]
    fn selected_skips_user_and_project_layers_only() {
        let dirs = RulesDirs {
            system: vec![PathBuf::from("/operator/rules")],
            user: vec![PathBuf::from("/home/user/rules")],
            project: vec![PathBuf::from("/project/.phoenix/rules")],
        };
        assert_eq!(
            dirs.selected(false),
            vec![
                PathBuf::from("/operator/rules"),
                PathBuf::from("/home/user/rules"),
                PathBuf::from("/project/.phoenix/rules"),
            ]
        );
        assert_eq!(dirs.selected(true), vec![PathBuf::from("/operator/rules")]);
    }

    #[test]
    fn discovery_includes_project_rules_under_the_workspace() {
        let dirs = discover_rules_dirs(Path::new("/workspace"));
        assert_eq!(
            dirs.project,
            vec![PathBuf::from("/workspace/.phoenix/rules")]
        );
    }

    #[test]
    fn loading_merges_directories_and_ignores_other_files() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        std::fs::write(
            first.path().join("a.rules"),
            "prefix_rule(pattern = [\"ls\"], decision = \"allow\")\n",
        )
        .unwrap();
        std::fs::write(second.path().join("b.rules.txt"), "not parsed\n").unwrap();
        std::fs::write(
            second.path().join("c.rules"),
            "prefix_rule(pattern = [\"rm\"], decision = \"forbidden\", justification = \"dangerous\")\n",
        )
        .unwrap();
        std::fs::write(second.path().join("ignored.txt"), "prefix_rule(\n").unwrap();

        let missing = first.path().join("does-not-exist");
        let loaded = load_policy_from_dirs(&[
            first.path().to_path_buf(),
            missing,
            second.path().to_path_buf(),
        ])
        .unwrap();
        assert!(loaded.warnings.is_empty());
        assert_eq!(loaded.files.len(), 2);
        assert_eq!(loaded.policy.rules().len(), 2);
        assert_eq!(
            loaded.policy.rules().get("rm").unwrap()[0].decision,
            Decision::Forbidden
        );
    }

    #[test]
    fn parse_failures_degrade_to_an_empty_policy_with_warnings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("good.rules"),
            "prefix_rule(pattern = [\"ls\"])\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("broken.rules"),
            "prefix_rule(pattern = [\"rm\"], decision = \"nope\")\n",
        )
        .unwrap();
        let loaded = load_policy_from_dirs(&[dir.path().to_path_buf()]).unwrap();
        assert_eq!(loaded.files.len(), 2);
        assert_eq!(loaded.warnings.len(), 1);
        assert!(loaded.warnings[0].contains("invalid decision: nope"));
        assert!(loaded.policy.is_empty());
    }
