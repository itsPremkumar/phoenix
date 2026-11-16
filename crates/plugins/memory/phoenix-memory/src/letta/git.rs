use std::path::Path;
use std::process::Command;

use crate::letta::error::{LettaError, LettaResult};

pub const GIT: &str = "git";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub revision: String,
    pub message: String,
    pub author: String,
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
    pub status: i32,
}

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

pub fn head(directory: &Path) -> LettaResult<String> {
    run_checked(directory, &["rev-parse", "HEAD"])
}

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

pub fn changed_paths(directory: &Path) -> LettaResult<Vec<String>> {
    let output = run(directory, &["status", "--porcelain"])?;
    Ok(output
        .stdout
        .lines()
        .filter_map(|line| line.get(3..))
        .map(|path| path.to_string())
        .collect())
}

pub fn diff(directory: &Path) -> LettaResult<String> {
    run_checked(directory, &["diff", "HEAD"])
}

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
