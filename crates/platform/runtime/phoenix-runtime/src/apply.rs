//! `git apply --3way` support for `phoenix apply`.
//!
//! The stored turn diff of a task is written to a temporary file and applied with the system
//! `git` binary, mirroring Codex's task-diff flow. `--3way` lets git fall back to a three-way
//! merge from the `index` blob ids the turn-diff renderer emits, so a diff still applies when
//! the working tree moved on. The command's output is parsed into a bounded subset of the
//! path reports git prints (applied, skipped, conflicted); anything unrecognized is left to
//! the caller's stdout/stderr diagnostics.

use std::path::Path;
use std::process::Command;

use thiserror::Error;

/// Git configuration that rejects implicitly discovered bare repositories while preserving
/// repositories selected explicitly through `GIT_DIR` or `--git-dir`.
pub const SAFE_BARE_REPOSITORY_CONFIG: &str = "safe.bareRepository=explicit";

/// Failures that prevent `git apply` from running at all.
#[derive(Debug, Error)]
pub enum ApplyError {
    /// The `git` binary could not be started.
    #[error("git is required to apply a stored diff but could not be started: {0}")]
    GitUnavailable(#[source] std::io::Error),
    /// The working directory is not inside a git repository.
    #[error("`{root}` is not a git repository (git said: {message})")]
    NotARepository { root: String, message: String },
    /// The temporary patch file could not be prepared.
    #[error("cannot prepare the patch file: {0}")]
    TempFile(#[source] std::io::Error),
}

/// Outcome of one `git apply --3way` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyGitResult {
    pub exit_code: i32,
    pub applied_paths: Vec<String>,
    pub skipped_paths: Vec<String>,
    pub conflicted_paths: Vec<String>,
    pub stdout: String,
    pub stderr: String,
}

/// Applies `diff` inside the repository containing `cwd` with `git apply --3way`.
pub fn apply_git_patch(cwd: &Path, diff: &str) -> Result<ApplyGitResult, ApplyError> {
    let root = resolve_git_root(cwd)?;
    let directory = tempfile::tempdir().map_err(ApplyError::TempFile)?;
    let patch_path = directory.path().join("phoenix-task.diff");
    std::fs::write(&patch_path, diff).map_err(ApplyError::TempFile)?;

    let output = Command::new("git")
        .arg("-c")
        .arg(SAFE_BARE_REPOSITORY_CONFIG)
        .arg("apply")
        .arg("--3way")
        .arg(&patch_path)
        .current_dir(&root)
        .output()
        .map_err(ApplyError::GitUnavailable)?;

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let (applied_paths, skipped_paths, conflicted_paths) = parse_git_apply_output(&stdout, &stderr);
    Ok(ApplyGitResult {
        exit_code: output.status.code().unwrap_or(-1),
        applied_paths,
        skipped_paths,
        conflicted_paths,
        stdout,
        stderr,
    })
}

/// Finds the repository root for `cwd`, reporting git's own message when there is none.
fn resolve_git_root(cwd: &Path) -> Result<std::path::PathBuf, ApplyError> {
    let output = Command::new("git")
        .arg("-c")
        .arg(SAFE_BARE_REPOSITORY_CONFIG)
        .arg("rev-parse")
        .arg("--show-toplevel")
        .current_dir(cwd)
        .output()
        .map_err(ApplyError::GitUnavailable)?;
    if !output.status.success() {
        return Err(ApplyError::NotARepository {
            root: cwd.display().to_string(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(std::path::PathBuf::from(root))
}

/// Extracts applied, skipped and conflicted paths from `git apply` output.
///
/// This is a bounded subset of what git prints: the common one-line-per-path forms (including
/// quoted paths) are recognized, and when a message cannot be tied to a path it still marks
/// resolution as failed through the exit code. Paths are deduplicated per bucket.
pub fn parse_git_apply_output(
    stdout: &str,
    stderr: &str,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut applied: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut conflicted: Vec<String> = Vec::new();

    let combined = match (stdout.is_empty(), stderr.is_empty()) {
        (_, true) => stdout.to_string(),
        (true, false) => stderr.to_string(),
        (false, false) => format!("{stdout}\n{stderr}"),
    };

    for line in combined
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
    {
        if line.starts_with("Checking patch ") {
            continue;
        }
        if let Some(rest) = ["Applied patch to ", "Applied patch "]
            .iter()
            .find_map(|prefix| line.strip_prefix(prefix))
        {
            if let Some(path) = rest.strip_suffix(" with conflicts.") {
                conflicted.push(unquote_path(path));
            } else if let Some(path) = rest.strip_suffix(" cleanly.") {
                applied.push(unquote_path(path));
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("U ") {
            conflicted.push(unquote_path(rest));
            continue;
        }
        if let Some(rest) = line.strip_prefix("Skipped patch '") {
            if let Some(path) = rest.strip_suffix("'.") {
                skipped.push(unquote_path(path));
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("error: patch failed: ") {
            skipped.push(unquote_path(strip_line_suffix(rest)));
            continue;
        }
        if let Some(rest) = line.strip_prefix("error: ") {
            if let Some(path) = [
                ": patch does not apply",
                ": does not match index",
                ": does not exist in index",
                ": already exists in the working directory",
                ": File exists",
            ]
            .iter()
            .find_map(|suffix| rest.strip_suffix(suffix))
            {
                skipped.push(unquote_path(path));
            }
        }
    }

    dedupe(&mut applied);
    dedupe(&mut skipped);
    dedupe(&mut conflicted);
    (applied, skipped, conflicted)
}

/// Drops a trailing `:<line>` from a `patch failed` path report.
fn strip_line_suffix(path: &str) -> &str {
    if let Some((head, tail)) = path.rsplit_once(':') {
        if !tail.is_empty() && tail.chars().all(|character| character.is_ascii_digit()) {
            return head;
        }
    }
    path
}

/// Unquotes a git-reported path (single quotes, or C-style double quotes for special
/// characters) and normalizes separators.
fn unquote_path(path: &str) -> String {
    let path = path.trim();
    let unquoted = if path.starts_with('"') && path.ends_with('"') && path.len() >= 2 {
        let inner = &path[1..path.len() - 1];
        let mut result = String::with_capacity(inner.len());
        let mut characters = inner.chars();
        while let Some(character) = characters.next() {
            if character != '\\' {
                result.push(character);
                continue;
            }
            match characters.next() {
                Some('n') => result.push('\n'),
                Some('t') => result.push('\t'),
                Some('r') => result.push('\r'),
                Some('"') => result.push('"'),
                Some('\\') => result.push('\\'),
                Some(other) => result.push(other),
                None => result.push('\\'),
            }
        }
        result
    } else if path.starts_with('\'') && path.ends_with('\'') && path.len() >= 2 {
        path[1..path.len() - 1].to_string()
    } else {
        path.to_string()
    };
    unquoted.replace('\\', "/")
}

fn dedupe(paths: &mut Vec<String>) {
    paths.sort();
    paths.dedup();
}

#[cfg(test)]
mod tests {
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
    }
}
