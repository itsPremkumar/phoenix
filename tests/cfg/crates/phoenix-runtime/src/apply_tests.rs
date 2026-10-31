// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-runtime\src\apply.rs
// original inline module name: tests

    use super::*;
    use std::path::Path;
    use std::process::Command;
    use tempfile::tempdir;

    fn write(root: &Path, name: &str, content: &str) {
        std::fs::write(root.join(name), content).unwrap();
    }

    fn git(root: &Path, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("git is required for apply tests")
    }

    fn init_repository(root: &Path) {
        assert!(git(root, &["init", "--quiet"]).status.success());
        for args in [
            ["config", "core.autocrlf", "false"],
            ["config", "user.email", "phoenix@example.invalid"],
            ["config", "user.name", "Phoenix Tests"],
        ] {
            assert!(git(root, &args).status.success());
        }
    }

    fn commit_all(root: &Path, message: &str) {
        assert!(git(root, &["add", "."]).status.success());
        assert!(git(root, &["commit", "--quiet", "-m", message])
            .status
            .success());
    }

    #[test]
    fn recognizes_a_clean_three_way_apply() {
        let stderr = "Applied patch to 'file.txt' cleanly.\n";
        let (applied, skipped, conflicted) = parse_git_apply_output("", stderr);
        assert_eq!(applied, ["file.txt"]);
        assert!(skipped.is_empty());
        assert!(conflicted.is_empty());
    }

    #[test]
    fn recognizes_three_way_conflicts() {
        let stderr = "Applied patch to 'file.txt' with conflicts.\nU file.txt\n";
        let (applied, skipped, conflicted) = parse_git_apply_output("", stderr);
        assert!(applied.is_empty());
        assert!(skipped.is_empty());
        assert_eq!(conflicted, ["file.txt"]);
    }

    #[test]
    fn recognizes_index_failures_as_skipped() {
        let stderr = "error: file.txt: does not match index\nerror: added.txt: does not exist in index\nPerforming three-way merge...\nerror: added.txt: cannot read the current contents of 'added.txt'\nerror: added.txt: patch does not apply\n";
        let (applied, skipped, conflicted) = parse_git_apply_output("", stderr);
        assert!(applied.is_empty());
        assert!(conflicted.is_empty());
        assert_eq!(skipped, ["added.txt", "file.txt"]);
    }

    #[test]
    fn recognizes_patch_failed_reports_as_skipped() {
        let stderr = "error: patch failed: nested/file.txt:3\nerror: nested/file.txt: patch does not apply\n";
        let (_, skipped, _) = parse_git_apply_output("", stderr);
        assert_eq!(skipped, ["nested/file.txt"]);
    }

    #[test]
    fn unescapes_quoted_paths() {
        let stderr =
            "Applied patch to \"tab\\tname.txt\" cleanly.\nSkipped patch 'spaced name.txt'.\n";
        let (applied, skipped, _) = parse_git_apply_output("", stderr);
        assert_eq!(applied, ["tab\tname.txt"]);
        assert_eq!(skipped, ["spaced name.txt"]);
    }

    #[test]
    fn applies_a_fixture_diff_into_a_repository() {
        let dir = tempdir().unwrap();
        init_repository(dir.path());
        write(dir.path(), "file.txt", "one\ntwo\nthree\n");
        commit_all(dir.path(), "base");

        let diff = "diff --git a/file.txt b/file.txt\n--- a/file.txt\n+++ b/file.txt\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n";
        let result = apply_git_patch(dir.path(), diff).expect("git runs");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("file.txt")).unwrap(),
            "one\nTWO\nthree\n"
        );
    }

    #[test]
    fn applies_an_add_file_diff_into_a_repository() {
        let dir = tempdir().unwrap();
        init_repository(dir.path());
        write(dir.path(), "file.txt", "one\n");
        commit_all(dir.path(), "base");

        let diff = "diff --git a/added.txt b/added.txt\nnew file mode 100644\n--- /dev/null\n+++ b/added.txt\n@@ -0,0 +1,2 @@\n+hello\n+world\n";
        let result = apply_git_patch(dir.path(), diff).expect("git runs");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("added.txt")).unwrap(),
            "hello\nworld\n"
        );
    }

    #[test]
    fn reports_conflicts_with_gits_output() {
        // Author the patch in one repository: base -> theirs.
        let source = tempdir().unwrap();
        init_repository(source.path());
        write(source.path(), "file.txt", "one\ntwo-base\nthree\n");
        commit_all(source.path(), "base");
        write(source.path(), "file.txt", "one\ntwo-ours\nthree\n");
        commit_all(source.path(), "ours");
        write(source.path(), "file.txt", "one\ntwo-theirs\nthree\n");
        let generated = git(source.path(), &["diff", "HEAD~1"]);
        assert!(generated.status.success());
        let diff = String::from_utf8_lossy(&generated.stdout).into_owned();

        // Apply it to a second repository that shares the base/ours history but has never had
        // its worktree rewritten: `--3way` implies `--index` and compares against the index's
        // stat cache, so rewriting the file with the same bytes can look dirty depending on
        // timestamp granularity on Windows.
        let dir = tempdir().unwrap();
        init_repository(dir.path());
        write(dir.path(), "file.txt", "one\ntwo-base\nthree\n");
        commit_all(dir.path(), "base");
        write(dir.path(), "file.txt", "one\ntwo-ours\nthree\n");
        commit_all(dir.path(), "ours");

        let result = apply_git_patch(dir.path(), &diff).expect("git runs");
        assert_ne!(result.exit_code, 0);
        assert_eq!(
            result.conflicted_paths,
            ["file.txt"],
            "stdout: {}stderr: {}",
            result.stdout,
            result.stderr
        );
        assert!(
            result.stderr.contains("with conflicts"),
            "{}",
            result.stderr
        );
    }

    #[test]
    fn reports_unappliable_patches_as_skipped() {
        let dir = tempdir().unwrap();
        init_repository(dir.path());
        write(dir.path(), "file.txt", "one\ntwo\nthree\n");
        commit_all(dir.path(), "base");

        let diff = "diff --git a/file.txt b/file.txt\n--- a/file.txt\n+++ b/file.txt\n@@ -1,3 +1,3 @@\n one\n-different\n+CHANGED\n three\n";
        let result = apply_git_patch(dir.path(), diff).expect("git runs");
        assert_ne!(result.exit_code, 0);
        assert_eq!(result.skipped_paths, ["file.txt"]);
    }

    #[test]
    fn rejects_a_directory_without_a_repository() {
        let dir = tempdir().unwrap();
        match apply_git_patch(dir.path(), "diff --git a/x b/x\n") {
            Err(ApplyError::NotARepository { .. }) => {}
            other => panic!("expected NotARepository, got {other:?}"),
        }
