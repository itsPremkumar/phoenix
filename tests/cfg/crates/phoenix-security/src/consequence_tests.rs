// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\consequence.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn a_write_reaches_the_path_it_names() {
        let consequence = analyze(
            "fs_write",
            RiskLevel::Mutating,
            &json!({"path": "src/main.rs", "content": "x"}),
        );
        assert_eq!(consequence.touches, vec!["src/main.rs".to_string()]);
        assert!(consequence.protected.is_empty());
        assert!(consequence.reversible);
    }

    #[test]
    fn a_write_to_a_protected_path_is_named() {
        let consequence = analyze("fs_write", RiskLevel::Mutating, &json!({"path": ".env"}));
        assert_eq!(consequence.protected, vec![".env".to_string()]);
        assert!(consequence.summary.contains("protected"));
    }

    #[test]
    fn a_shell_command_is_not_claimed_to_be_reversible() {
        let consequence = analyze(
            "shell_exec",
            RiskLevel::Destructive,
            &json!({"program": "rm", "args": ["-rf", "build"]}),
        );
        assert!(!consequence.reversible);
        assert!(consequence
            .irreversible_reason
            .as_deref()
            .unwrap_or_default()
            .contains("not known"));
    }

    #[test]
    fn a_copy_names_its_source_and_destination() {
        let consequence = analyze(
            "fs_copy",
            RiskLevel::Mutating,
            &json!({"source": "templates/app", "destination": "src/app"}),
        );
        assert!(consequence.touches.contains(&"templates/app".to_string()));
        assert!(consequence.touches.contains(&"src/app".to_string()));
    }

    #[test]
    fn a_patch_names_every_file_it_touches() {
        let consequence = analyze(
            "apply_patch",
            RiskLevel::Mutating,
            &json!({"patch": "*** Begin Patch\n*** Add File: a.txt\n+x\n*** Update File: b.txt\n@@\n-a\n+b\n*** End Patch"}),
        );
        assert!(consequence.touches.contains(&"a.txt".to_string()));
        assert!(consequence.touches.contains(&"b.txt".to_string()));
    }

    #[test]
    fn a_git_directory_is_protected() {
        assert!(is_protected(".git/config"));
        assert!(!is_protected("src/main.rs"));
    }
