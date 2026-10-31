// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-runtime\src\review.rs
// original inline module name: tests

    use super::*;

    fn git_ok(cwd: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("git must be installed to run review tests");
        assert!(
            output.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn init_repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        git_ok(dir.path(), &["init", "-b", "main"]);
        git_ok(dir.path(), &["config", "user.name", "Phoenix Tests"]);
        git_ok(
            dir.path(),
            &["config", "user.email", "tests@phoenix.invalid"],
        );
        dir
    }

    fn commit_all(cwd: &Path, message: &str) -> String {
        git_ok(cwd, &["add", "-A"]);
        git_ok(cwd, &["commit", "-m", message]);
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(cwd)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    #[test]
    fn uncommitted_review_includes_worktree_diff_and_untracked_files() {
        let dir = init_repo();
        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        commit_all(dir.path(), "initial");
        std::fs::write(dir.path().join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(dir.path().join("b.txt"), "brand new\n").unwrap();

        let context = resolve_review(dir.path(), ReviewTarget::Uncommitted).unwrap();
        assert_eq!(context.hint, "current changes");
        assert!(context.prompt.contains("Review scope: uncommitted changes"));
        assert!(context.prompt.contains("+two"), "{}", context.prompt);
        assert!(context.prompt.contains("- b.txt"), "{}", context.prompt);
        assert!(context.prompt.contains("brand new"), "{}", context.prompt);
        assert!(context.prompt.contains("</review_context>"));
    }

    #[test]
    fn uncommitted_review_works_before_the_first_commit() {
        let dir = init_repo();
        std::fs::write(dir.path().join("new.txt"), "hello\n").unwrap();
        let context = resolve_review(dir.path(), ReviewTarget::Uncommitted).unwrap();
        assert!(
            context.prompt.contains("no commits yet"),
            "{}",
            context.prompt
        );
        assert!(context.prompt.contains("new.txt"));
        assert!(context.prompt.contains("hello"));
    }

    #[test]
    fn commit_review_includes_sha_title_and_patch() {
        let dir = init_repo();
        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        let first = commit_all(dir.path(), "initial");
        std::fs::write(dir.path().join("a.txt"), "one\ntwo\n").unwrap();
        commit_all(dir.path(), "second");

        let context = resolve_review(
            dir.path(),
            ReviewTarget::Commit {
                sha: first.clone(),
                title: Some("initial".into()),
            },
        )
        .unwrap();
        assert_eq!(context.hint, format!("commit {}: initial", &first[..7]));
        assert!(context.prompt.contains("\"initial\""));
        assert!(context.prompt.contains("+one"), "{}", context.prompt);
    }

    #[test]
    fn base_review_uses_the_merge_base() {
        let dir = init_repo();
        std::fs::write(dir.path().join("a.txt"), "base\n").unwrap();
        commit_all(dir.path(), "base");
        git_ok(dir.path(), &["checkout", "-b", "feature"]);
        std::fs::write(dir.path().join("a.txt"), "base\nfeature change\n").unwrap();
        commit_all(dir.path(), "feature");

        let context = resolve_review(
            dir.path(),
            ReviewTarget::Base {
                branch: "main".into(),
            },
        )
        .unwrap();
        assert_eq!(context.hint, "changes against 'main'");
        assert!(context.prompt.contains("merge base"), "{}", context.prompt);
        assert!(
            context.prompt.contains("+feature change"),
            "{}",
            context.prompt
        );
    }

    #[test]
    fn custom_review_requires_non_empty_instructions() {
        let dir = tempfile::tempdir().unwrap();
        let error = resolve_review(
            dir.path(),
            ReviewTarget::Custom {
                instructions: "   ".into(),
            },
        )
        .unwrap_err();
        assert!(matches!(error, ReviewError::EmptyPrompt));

        let context = resolve_review(
            dir.path(),
            ReviewTarget::Custom {
                instructions: "Check the retry logic.\nSecond line ignored for the hint.".into(),
            },
        )
        .unwrap();
        assert_eq!(context.hint, "Check the retry logic.");
        assert!(context.prompt.contains("<review_instructions>"));
        assert!(context.prompt.contains("retry logic"));
    }

    #[test]
    fn non_repositories_fail_with_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let error = resolve_review(dir.path(), ReviewTarget::Uncommitted).unwrap_err();
        assert!(
            matches!(error, ReviewError::NotARepository { .. }),
            "{error:?}"
        );
    }

    #[test]
    fn oversized_contexts_are_truncated_on_a_char_boundary() {
        let dir = init_repo();
        let big = "x".repeat(300_000);
        std::fs::write(dir.path().join("big.txt"), format!("{big}\n")).unwrap();
        commit_all(dir.path(), "big");
        std::fs::write(dir.path().join("big.txt"), format!("{big}y\n")).unwrap();

        let context = resolve_review(dir.path(), ReviewTarget::Uncommitted).unwrap();
        assert!(context.prompt.contains("review context truncated"));
        // The prompt stays bounded by the cap plus a fixed instruction envelope.
        assert!(context.prompt.len() < MAX_REVIEW_CONTEXT_BYTES + 4096);
    }
