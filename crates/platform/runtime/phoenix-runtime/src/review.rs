//! Git-backed review context for `phoenix exec review`.
//!
//! Codex points the model at the repository and has it run git itself. Phoenix collects a
//! bounded diff up front instead, so review works identically under any tool policy — including
//! read-only runs where shell access is unavailable. The composed prompt is a behavioral
//! reimplementation; no Codex prompt text is copied.

use std::io::Read;
use std::path::Path;
use std::process::Command;

use thiserror::Error;

/// What a review run should inspect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewTarget {
    /// Staged, unstaged, and untracked changes in the working tree.
    Uncommitted,
    /// Changes relative to the merge base with the given branch.
    Base { branch: String },
    /// Changes introduced by one commit.
    Commit { sha: String, title: Option<String> },
    /// Operator-provided review instructions; no diff is collected.
    Custom { instructions: String },
}

/// A resolved review prompt plus a short human-facing description of its scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewContext {
    /// Short description such as `current changes` or `commit abc1234`.
    pub hint: String,
    /// The full prompt sent to the agent.
    pub prompt: String,
}

/// Largest diff/context section embedded in a review prompt.
pub const MAX_REVIEW_CONTEXT_BYTES: usize = 256 * 1024;
/// Largest excerpt read from a single untracked file.
const MAX_UNTRACKED_FILE_BYTES: usize = 64 * 1024;

#[derive(Debug, Error)]
pub enum ReviewError {
    #[error("git is required for code review but could not be started: {0}")]
    GitUnavailable(#[source] std::io::Error),
    #[error("`{root}` is not a git repository (git said: {message})")]
    NotARepository { root: String, message: String },
    #[error("git command `{command}` failed: {message}")]
    GitFailed { command: String, message: String },
    #[error("review prompt cannot be empty")]
    EmptyPrompt,
}

/// Resolve a review target into the prompt string for one non-interactive turn.
pub fn resolve_review(cwd: &Path, target: ReviewTarget) -> Result<ReviewContext, ReviewError> {
    match target {
        ReviewTarget::Custom { instructions } => {
            let instructions = instructions.trim();
            if instructions.is_empty() {
                return Err(ReviewError::EmptyPrompt);
            }
            Ok(ReviewContext {
                hint: first_line(instructions),
                prompt: review_prompt(None, instructions.to_string()),
            })
        }
        ReviewTarget::Uncommitted => {
            let mut body = String::new();
            body.push_str("Worktree diff (staged and unstaged changes");
            if has_head(cwd) {
                body.push_str(" against HEAD):\n");
                let diff = run_git(cwd, &["diff", "--no-color", "HEAD"])?;
                body.push_str(&diff_or_empty(&diff));
            } else {
                body.push_str("; this repository has no commits yet):\n");
                let diff = run_git(cwd, &["diff", "--no-color"])?;
                body.push_str(&diff_or_empty(&diff));
            }
            body.push_str(&untracked_section(cwd)?);
            Ok(ReviewContext {
                hint: "current changes".into(),
                prompt: review_prompt(
                    Some("uncommitted changes (staged, unstaged, and untracked files)"),
                    body,
                ),
            })
        }
        ReviewTarget::Base { branch } => {
            let branch = branch.trim();
            if branch.is_empty() {
                return Err(ReviewError::EmptyPrompt);
            }
            let merge_base = run_git(cwd, &["merge-base", "HEAD", branch]).ok();
            let (diff, scope) = match merge_base.as_deref().map(str::trim) {
                Some(base) if !base.is_empty() => (
                    run_git(cwd, &["diff", "--no-color", base])?,
                    format!("changes against `{branch}` (merge base `{base}`)"),
                ),
                _ => (
                    run_git(cwd, &["diff", "--no-color", branch])?,
                    format!("changes against `{branch}` (merge base unavailable; direct diff)"),
                ),
            };
            Ok(ReviewContext {
                hint: format!("changes against '{branch}'"),
                prompt: review_prompt(Some(&scope), diff_or_empty(&diff)),
            })
        }
        ReviewTarget::Commit { sha, title } => {
            let sha = sha.trim();
            if sha.is_empty() {
                return Err(ReviewError::EmptyPrompt);
            }
            let diff = run_git(cwd, &["show", "--no-color", "--format=", "--patch", sha])?;
            let scope = match title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                Some(title) => format!("changes introduced by commit `{sha}` (\"{title}\")"),
                None => format!("changes introduced by commit `{sha}`"),
            };
            let short = sha.chars().take(7).collect::<String>();
            Ok(ReviewContext {
                hint: match title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                    Some(title) => format!("commit {short}: {title}"),
                    None => format!("commit {short}"),
                },
                prompt: review_prompt(Some(&scope), diff_or_empty(&diff)),
            })
        }
    }
}

/// Compose the review instruction block. `scope` is `None` for custom instructions.
fn review_prompt(scope: Option<&str>, mut body: String) -> String {
    let truncated = truncate_utf8(&mut body, MAX_REVIEW_CONTEXT_BYTES);
    if truncated {
        body.push_str("\n[... review context truncated ...]\n");
    }
    let mut prompt = String::new();
    if let Some(scope) = scope {
        prompt.push_str(
            "Provide a prioritized code review of the changes described below. Report actionable \
             findings ordered by severity, and call out bugs, security risks, behavioral \
             regressions and missing tests. Cite file paths and the relevant lines.\n\n",
        );
        prompt.push_str(&format!("Review scope: {scope}\n\n"));
        prompt.push_str("<review_context>\n");
        prompt.push_str(&body);
        prompt.push_str("</review_context>\n\n");
        prompt.push_str(
            "If the context was truncated, note which parts you could not fully inspect. If there \
             are no findings, say so explicitly.\n",
        );
    } else {
        prompt.push_str(
            "Provide a code review guided by the instructions below. Report actionable findings \
             ordered by severity, citing file paths and the relevant lines.\n\n",
        );
        prompt.push_str("<review_instructions>\n");
        prompt.push_str(&body);
        prompt.push_str("</review_instructions>\n\n");
        prompt.push_str("If there are no findings, say so explicitly.\n");
    }
    prompt
}

fn diff_or_empty(diff: &str) -> String {
    if diff.trim().is_empty() {
        "(no changes)\n".to_string()
    } else {
        diff.to_string()
    }
}

fn has_head(cwd: &Path) -> bool {
    run_git(cwd, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok()
}

/// List untracked paths and append bounded UTF-8 excerpts of their contents.
fn untracked_section(cwd: &Path) -> Result<String, ReviewError> {
    let listing = run_git(cwd, &["ls-files", "--others", "--exclude-standard"])?;
    let paths = listing
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    let mut section = String::new();
    if paths.is_empty() {
        return Ok(section);
    }
    section.push_str("\nUntracked files:\n");
    for path in paths {
        section.push_str(&format!("- {path}\n"));
        let full = cwd.join(path);
        if let Some(excerpt) = read_excerpt(&full) {
            section.push_str("```\n");
            section.push_str(&excerpt);
            if !excerpt.ends_with('\n') {
                section.push('\n');
            }
            section.push_str("```\n");
        }
    }
    Ok(section)
}

fn read_excerpt(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut buffer = Vec::new();
    file.by_ref()
        .take((MAX_UNTRACKED_FILE_BYTES + 1) as u64)
        .read_to_end(&mut buffer)
        .ok()?;
    if buffer.contains(&0) {
        return Some("[binary or non-UTF-8 file; contents omitted]".into());
    }
    let truncated = buffer.len() > MAX_UNTRACKED_FILE_BYTES;
    buffer.truncate(MAX_UNTRACKED_FILE_BYTES);
    let mut text = String::from_utf8_lossy(&buffer).into_owned();
    if truncated {
        text.push_str("\n[truncated]");
    }
    Some(text)
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<String, ReviewError> {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(ReviewError::GitUnavailable)?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if message
        .to_ascii_lowercase()
        .contains("not a git repository")
    {
        return Err(ReviewError::NotARepository {
            root: cwd.display().to_string(),
            message: message.chars().take(512).collect(),
        });
    }
    Err(ReviewError::GitFailed {
        command: format!("git {}", args.join(" ")),
        message: message.chars().take(2048).collect(),
    })
}

/// Truncate `input` in place at a UTF-8 character boundary. Returns whether bytes were removed.
fn truncate_utf8(input: &mut String, max_bytes: usize) -> bool {
    if input.len() <= max_bytes {
        return false;
    }
    let mut cut = max_bytes;
    while cut > 0 && !input.is_char_boundary(cut) {
        cut -= 1;
    }
    input.truncate(cut);
    true
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_string()
}

#[cfg(test)]
mod tests {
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
}
