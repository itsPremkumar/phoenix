// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\context.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn globs_match_the_way_the_method_expects() {
        assert!(glob_matches("answers/key.md", "answers/*.md"));
        assert!(glob_matches("answers/deep/key.md", "answers/*.md"));
        assert!(glob_matches("answers/key.md", "*.md"));
        assert!(!glob_matches("questions/key.md", "answers/*.md"));
        assert!(glob_matches("a/b.txt", "*.txt"));
    }

    #[test]
    fn a_grader_verdict_is_refused_by_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("deterministic_eval_result.json"), "{}").unwrap();
        let error = assert_no_grader_verdicts(dir.path()).unwrap_err();
        assert!(error.to_string().contains("its NAME"));
    }

    #[test]
    fn a_grader_verdict_is_refused_by_content() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("notes.md"),
            "the report ends with {\"pass_rate\": 0.5}",
        )
        .unwrap();
        let error = assert_no_grader_verdicts(dir.path()).unwrap_err();
        assert!(error.to_string().contains("pass_rate"));
    }

    #[test]
    fn a_clean_tree_passes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "the agent wrote a report").unwrap();
        assert_no_grader_verdicts(dir.path()).unwrap();
    }

    #[test]
    fn an_answer_key_path_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("answers")).unwrap();
        std::fs::write(dir.path().join("answers").join("key.md"), "x").unwrap();
        let error = assert_no_leak_paths(dir.path(), &["answers/*.md".to_string()]).unwrap_err();
        assert!(error.to_string().contains("answer-key path"));
    }
