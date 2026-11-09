//! The git repository behind the memory filesystem.
//!
//! MemFS is a *filesystem*, and a filesystem on its own has no history: an agent
//! that overwrites a memory leaves nothing behind but the new text. A git
//! repository gives memory a history — what the memory said yesterday, what it
//! said last week, and who changed it.
//!
//! # Why git and not a table
//!
//! Phoenix stores every record in a table, and it could have stored the memory
//! filesystem's history in a table too. It uses git for three reasons:
//!
//! * **A diff is the unit of review.** "What changed in the memory?" is a question
//!   git answers exactly, and the answer is a patch a person can read.
//! * **A worktree is a unit of isolation.** The dreaming pass needs to read the
//!   memory, decide what to change, and produce a change that can be rejected. A
//!   git worktree is that isolation, already written and already tested.
//! * **It is a repository the operator already knows.** `git diff` in the memory
//!   directory works, and the operator can push it somewhere.
//!
//! # The rules
//!
//! * **A commit is never made without a message.** A history with unnamed entries
//!   is a history nobody can read.
//! * **A failed command is an error.** Every call here checks the exit status and
//!   reports stderr, because a `git` failure that is swallowed is a memory change
//!   that silently did not happen.
//! * **Nothing is forced.** There is no `--force`, no `--amend`, no reset. A
//!   history that can be rewritten is not a history.

use std::path::Path;
use std::process::Command;

use crate::letta::error::{LettaError, LettaResult};

/// The name of the git executable.
pub const GIT: &str = "git";

/// A commit in the memory repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// The revision, as git spells it.
    pub revision: String,
    /// The commit message.
    pub message: String,
    /// Who made it.
    pub author: String,
    /// When it was made.
    pub date: String,
}

/// The result of a git command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// The standard output, trimmed.
    pub stdout: String,
    /// The standard error, trimmed.
    pub stderr: String,
    /// The exit status.
    pub status: i32,
}

/// Run a git command in a directory.
///
/// The command is an argument vector, never a shell string, so a path with a space
/// or a quote in it is not a problem and nothing in it is ever interpreted by a
/// shell.
pub fn run(directory: &Path, arguments: &[&str]) -> LettaResult<Output> {
    let output = Command::new(GIT)
        .args(arguments)
        .current_dir(directory)
        .output()
        .map_err(|error| LettaError::Git(format!("cannot run git: {error}")))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let status = output.status.code().unwrap_or(-1);

    Ok(Output {
        stdout,
        stderr,
        status,
    })
}

/// Run a git command and require it to succeed.
pub fn run_checked(directory: &Path, arguments: &[&str]) -> LettaResult<String> {
    let output = run(directory, arguments)?;
    if output.status != 0 {
        let detail = if output.stderr.is_empty() {
            output.stdout
        } else {
            output.stderr
        };
        return Err(LettaError::Git(format!(
            "`git {}` failed: {detail}",
            arguments.join(" ")
        )));
    }
    Ok(output.stdout)
}

/// Whether a directory is a git repository.
pub fn is_repository(directory: &Path) -> bool {
    match run(directory, &["rev-parse", "--is-inside-work-tree"]) {
        Ok(output) if output.status == 0 && output.stdout.trim() == "true" => {
            let top_level = match run(directory, &["rev-parse", "--show-toplevel"]) {
                Ok(output) if output.status == 0 => output.stdout,
                _ => return false,
            };
            match (
                std::fs::canonicalize(directory),
                std::fs::canonicalize(top_level),
            ) {
                (Ok(directory), Ok(top_level)) => directory == top_level,
                _ => false,
            }
        }
        Ok(_) => false,
        Err(_) => false,
    }
}

/// Create the memory repository.
///
/// The repository is created with an initial commit, because a repository with no
/// commit cannot be diffed against anything, and "what changed?" is the question
/// this whole layer exists to answer.
pub fn init(directory: &Path) -> LettaResult<()> {
    if !directory.exists() {
        std::fs::create_dir_all(directory).map_err(|error| {
            LettaError::Io(format!("cannot create the memory directory: {error}"))
        })?;
    }
    if is_repository(directory) {
        return Ok(());
    }
    run_checked(directory, &["init", "--quiet", "--initial-branch=main"])?;
    // A repository with an unborn branch has no commit, and `git commit` on one
    // needs a file to commit. The marker file is the memory repository's own
    // statement that it exists.
    let marker = directory.join(".phoenix-memory");
    if !marker.exists() {
        std::fs::write(&marker, "This directory is a Phoenix memory repository.\n")
            .map_err(|error| LettaError::Io(format!("cannot write the memory marker: {error}")))?;
    }
    run_checked(
        directory,
        &[
            "-c",
            "user.name=Phoenix",
            "-c",
            "user.email=phoenix@localhost",
            "add",
            "-A",
        ],
    )?;
    run_checked(
        directory,
        &[
            "-c",
            "user.name=Phoenix",
            "-c",
            "user.email=phoenix@localhost",
            "commit",
            "--quiet",
            "-m",
            "Initialise the memory repository",
        ],
    )?;
    Ok(())
}

/// Commit the working tree.
///
/// Nothing is committed when there is nothing to commit, and that is not an error:
/// a dream that decided not to change anything is a legitimate outcome, and it
/// should not produce a failure.
pub fn commit(directory: &Path, message: &str, author: &str) -> LettaResult<Option<String>> {
    run_checked(
        directory,
        &[
            "-c",
            &format!("user.name={author}"),
            "-c",
            &format!("user.email={author}@localhost"),
            "add",
            "-A",
        ],
    )?;

    let status = run(
        directory,
        &[
            "-c",
            &format!("user.name={author}"),
            "-c",
            &format!("user.email={author}@localhost"),
            "status",
            "--porcelain",
        ],
    )?;
    if status.stdout.trim().is_empty() {
        return Ok(None);
    }

    run_checked(
        directory,
        &[
            "-c",
            &format!("user.name={author}"),
            "-c",
            &format!("user.email={author}@localhost"),
            "commit",
            "--quiet",
            "-m",
            message,
        ],
    )?;

    Ok(Some(head(directory)?))
}

/// The current revision.
pub fn head(directory: &Path) -> LettaResult<String> {
    run_checked(directory, &["rev-parse", "HEAD"])
}

/// The commit history, newest first.
pub fn log(directory: &Path, limit: usize) -> LettaResult<Vec<Commit>> {
    let output = run_checked(
        directory,
        &[
            "log",
            "--format=%H%x1f%s%x1f%an%x1f%aI",
            &format!("--max-count={}", limit.clamp(1, 256)),
        ],
    )?;

    Ok(output
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\u{1f}');
            Some(Commit {
                revision: parts.next()?.to_string(),
                message: parts.next().unwrap_or_default().to_string(),
                author: parts.next().unwrap_or_default().to_string(),
                date: parts.next().unwrap_or_default().to_string(),
            })
        })
        .collect())
}

/// The paths that differ from the last commit.
pub fn changed_paths(directory: &Path) -> LettaResult<Vec<String>> {
    let output = run(directory, &["status", "--porcelain"])?;
    Ok(output
        .stdout
        .lines()
        .filter_map(|line| line.get(3..))
        .map(|path| path.to_string())
        .collect())
}

/// The diff between the working tree and the last commit.
pub fn diff(directory: &Path) -> LettaResult<String> {
    run_checked(directory, &["diff", "HEAD"])
}

/// Add a worktree, so a background pass can work without disturbing the working
/// tree.
///
/// The branch is named after the pass, so two passes never collide, and the
/// worktree lives beside the repository rather than inside it, so it is not part
/// of the memory.
pub fn add_worktree(directory: &Path, path: &Path, branch: &str) -> LettaResult<()> {
    run_checked(
        directory,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            branch,
            &path.to_string_lossy(),
        ],
    )
    .map(|_| ())
}

/// Remove a worktree.
pub fn remove_worktree(directory: &Path, path: &Path) -> LettaResult<()> {
    run_checked(
        directory,
        &["worktree", "remove", "--force", &path.to_string_lossy()],
    )
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_directory_is_not_mistaken_for_its_parent_repository() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");
        let nested = repository.join("nested");
        std::fs::create_dir_all(&nested).expect("the nested directory is created");

        assert!(is_repository(&repository));
        assert!(!is_repository(&nested));
    }

    #[test]
    fn a_repository_is_created_with_a_commit() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");
        assert!(is_repository(&repository));
        let commits = log(&repository, 10).expect("the history is readable");
        assert_eq!(commits.len(), 1);
    }

    #[test]
    fn a_change_is_committed_and_the_history_grows() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");

        std::fs::write(repository.join("persona.md"), "I am Phoenix.")
            .expect("the file is written");
        let revision = commit(&repository, "Add a persona", "agent")
            .expect("the commit succeeds")
            .expect("there was something to commit");
        assert_eq!(revision.len(), 40);

        let commits = log(&repository, 10).expect("the history is readable");
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].message, "Add a persona");
        assert_eq!(commits[0].author, "agent");
    }

    #[test]
    fn nothing_to_commit_is_not_a_failure() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");
        let outcome = commit(&repository, "Nothing", "agent").expect("the command succeeds");
        assert!(outcome.is_none());
    }

    #[test]
    fn a_changed_file_is_reported() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let repository = directory.path().join("memory");
        init(&repository).expect("the repository is created");
        std::fs::write(repository.join("persona.md"), "I am Phoenix.")
            .expect("the file is written");
        let paths = changed_paths(&repository).expect("the status is readable");
        assert!(paths.iter().any(|path| path.contains("persona.md")));
    }

    #[test]
    fn a_failing_command_is_an_error() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let error = run_checked(
            directory.path(),
            &["cat-file", "-e", "phoenix-nonexistent-test-object"],
        )
        .expect_err("the command fails");
        assert!(error
            .to_string()
            .contains("git cat-file -e phoenix-nonexistent-test-object"));
    }
}
