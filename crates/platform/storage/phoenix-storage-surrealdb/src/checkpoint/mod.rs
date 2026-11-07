//! Git shadow checkpoints.
//!
//! A checkpoint is a commit that records the working tree without touching it: the
//! repository's own index and `HEAD` are never modified, and the commit lives on a
//! dedicated ref (`refs/phoenix-checkpoints/<id>`) instead of a branch. That makes a
//! checkpoint cheap to take before a risky edit and safe to keep afterwards: it does not
//! appear in `git log`, it does not change the branch, and it is removed only when the
//! operator asks for it.
//!
//! The commands are plain `git` plumbing:
//!
//! * the tree is built in a temporary index, so the repository's index is untouched;
//! * the commit is written with `commit-tree`, so nothing is staged;
//! * the ref is written with `update-ref`, so no branch moves.
//!
//! Restoring a checkpoint is deliberately conservative: it restores the tracked files to
//! the checkpointed state and leaves untracked files alone. A restore is a destructive
//! action, so it is reported as such and must be confirmed by the caller.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

/// The ref namespace the checkpoints live in.
pub const CHECKPOINT_REF_PREFIX: &str = "refs/phoenix-checkpoints/";

/// The counter that keeps every temporary index unique.
static INDEX_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Errors raised by the checkpoint store.
#[derive(Debug, thiserror::Error)]
pub enum CheckpointError {
    /// `git` could not be invoked.
    #[error("cannot invoke git: {0}")]
    Git(String),
    /// `git` ran but failed.
    #[error("git {command} failed: {message}")]
    CommandFailed { command: String, message: String },
    /// The directory is not a git repository.
    #[error("`{0}` is not inside a git repository")]
    NotARepository(String),
    /// The request was outside the store's bounds.
    #[error("invalid checkpoint request: {0}")]
    Invalid(String),
}

/// One checkpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// The checkpoint's identifier, which is also the name of its ref.
    pub id: String,
    /// The commit the checkpoint points at.
    pub commit: String,
    /// The tree the checkpoint holds.
    pub tree: String,
    /// The commit the checkpoint was taken against.
    pub parent: Option<String>,
    /// The message the checkpoint carries.
    pub message: String,
    /// The files the checkpoint changed relative to its parent.
    pub changed_files: Vec<String>,
}

/// The store of checkpoints for one repository.
#[derive(Debug, Clone)]
pub struct CheckpointStore {
    root: PathBuf,
}

impl CheckpointStore {
    /// Open the store for a repository.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, CheckpointError> {
        let root = root.into();
        if !root.join(".git").exists() {
            // A worktree or a bare repository keeps its git directory elsewhere.
            let inside = run_git(&root, &["rev-parse", "--is-inside-work-tree"])?;
            if inside.trim() != "true" {
                return Err(CheckpointError::NotARepository(root.display().to_string()));
            }
        }
        Ok(Self { root })
    }

    /// The repository this store belongs to.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Take a checkpoint of the current working tree.
    ///
    /// The tree is built in a temporary index so the repository's own index, `HEAD` and
    /// branches are never touched.
    pub fn create(&self, id: &str, message: &str) -> Result<Checkpoint, CheckpointError> {
        let id = validate_id(id)?;
        if message.len() > 512 {
            return Err(CheckpointError::Invalid(
                "the checkpoint message must be at most 512 bytes".into(),
            ));
        }
        // The temporary index lives outside the working tree: an index inside the tree
        // would be picked up by `git add --all` and land in the checkpoint itself. It
        // lives in the repository's own git directory (resolved by `git rev-parse
        // --git-path`, which also handles linked worktrees) rather than the system temp
        // folder, because on Windows the temp root can refuse file creation to
        // restricted processes with `Permission denied` while the git directory is
        // always writable — `git add` itself just wrote the object database there.
        // Every checkpoint uses its own temporary index, so two checkpoints never share
        // a lock file and a parallel run cannot disturb another one.
        let unique = format!(
            "{}-{}",
            std::process::id(),
            INDEX_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let scratch = format!("phoenix-checkpoint-{unique}.index");
        let git_path = run_git(&self.root, &["rev-parse", "--git-path", &scratch])?;
        let mut index = PathBuf::from(git_path.trim());
        if index.is_relative() {
            index = self.root.join(index);
        }
        let index_lock = index.with_file_name(format!("{scratch}.lock"));
        // A leftover index or lock from an interrupted run would make git refuse to
        // start, so both are cleared first.
        let _ = std::fs::remove_file(&index);
        let _ = std::fs::remove_file(&index_lock);
        let index_path = index.to_string_lossy().to_string();

        let head = run_git_with_env(
            &self.root,
            &["rev-parse", "HEAD"],
            &[("GIT_INDEX_FILE", &index_path)],
        )
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

        // Build the tree of the working tree: everything that would be committed.
        run_git_with_env(
            &self.root,
            &["add", "--all", "--force", "."],
            &[("GIT_INDEX_FILE", &index_path)],
        )?;
        let tree = run_git_with_env(
            &self.root,
            &["write-tree"],
            &[("GIT_INDEX_FILE", &index_path)],
        )?;
        let tree = tree.trim().to_string();
        let _ = std::fs::remove_file(&index);
        let _ = std::fs::remove_file(&index_lock);

        let mut args = vec!["commit-tree", tree.as_str()];
        if let Some(parent) = &head {
            args.push("-p");
            args.push(parent.as_str());
        }
        args.push("-m");
        args.push(message);
        let commit = run_git(&self.root, &args)?;
        let commit = commit.trim().to_string();

        let ref_name = format!("{CHECKPOINT_REF_PREFIX}{id}");
        run_git(
            &self.root,
            &["update-ref", ref_name.as_str(), commit.as_str()],
        )?;

        let changed_files = self.changed_files(&commit)?;
        Ok(Checkpoint {
            id: id.to_string(),
            commit,
            tree,
            parent: head,
            message: message.to_string(),
            changed_files,
        })
    }

    /// Every checkpoint, newest first.
    pub fn list(&self) -> Result<Vec<Checkpoint>, CheckpointError> {
        let output = run_git(
            &self.root,
            &[
                "for-each-ref",
                "--format=%(refname)%09%(objectname)%09%(contents:subject)",
                &format!("{CHECKPOINT_REF_PREFIX}*"),
            ],
        )?;
        let mut checkpoints = Vec::new();
        for line in output.lines() {
            let mut fields = line.split('\t');
            let Some(name) = fields.next() else {
                continue;
            };
            let Some(commit) = fields.next() else {
                continue;
            };
            let message = fields.next().unwrap_or("").to_string();
            let id = name
                .strip_prefix(CHECKPOINT_REF_PREFIX)
                .unwrap_or(name)
                .to_string();
            let tree = run_git(&self.root, &["rev-parse", &format!("{commit}^{{tree}}")])
                .unwrap_or_default()
                .trim()
                .to_string();
            let parent = run_git(&self.root, &["rev-parse", &format!("{commit}^")])
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
            let changed_files = self.changed_files(commit.trim()).unwrap_or_default();
            checkpoints.push(Checkpoint {
                id,
                commit: commit.trim().to_string(),
                tree,
                parent,
                message,
                changed_files,
            });
        }
        Ok(checkpoints)
    }

    /// Read one checkpoint.
    pub fn get(&self, id: &str) -> Result<Checkpoint, CheckpointError> {
        let id = validate_id(id)?;
        self.list()?
            .into_iter()
            .find(|checkpoint| checkpoint.id == id)
            .ok_or_else(|| CheckpointError::CommandFailed {
                command: "read checkpoint".into(),
                message: format!("no checkpoint named `{id}`"),
            })
    }

    /// The diff between a checkpoint and the current working tree.
    pub fn diff(&self, id: &str) -> Result<String, CheckpointError> {
        let checkpoint = self.get(id)?;
        let output = run_git(&self.root, &["diff", checkpoint.commit.as_str()])?;
        Ok(output)
    }

    /// The files a checkpoint changed relative to its parent.
    pub fn changed_files(&self, commit: &str) -> Result<Vec<String>, CheckpointError> {
        let output = run_git(
            &self.root,
            &["diff-tree", "--no-commit-id", "--name-only", "-r", commit],
        )?;
        Ok(output
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect())
    }

    /// Restore the tracked files to a checkpoint.
    ///
    /// Untracked files are left alone: a checkpoint records what was tracked, and deleting
    /// files the operator never committed would be a surprise.
    pub fn restore(&self, id: &str) -> Result<Vec<String>, CheckpointError> {
        let checkpoint = self.get(id)?;
        let before = run_git(&self.root, &["status", "--porcelain"])?;
        run_git(
            &self.root,
            &["checkout", checkpoint.commit.as_str(), "--", "."],
        )?;
        let after = run_git(&self.root, &["status", "--porcelain"])?;
        let mut changed = Vec::new();
        for line in after.lines() {
            let line = line.trim();
            if !line.is_empty() {
                changed.push(line.to_string());
            }
        }
        let _ = before;
        Ok(changed)
    }

    /// Remove a checkpoint's ref.
    pub fn remove(&self, id: &str) -> Result<(), CheckpointError> {
        let id = validate_id(id)?;
        run_git(
            &self.root,
            &["update-ref", "-d", &format!("{CHECKPOINT_REF_PREFIX}{id}")],
        )?;
        Ok(())
    }
}

/// Check that an identifier is safe to use as a ref name.
fn validate_id(id: &str) -> Result<&str, CheckpointError> {
    let id = id.trim();
    if id.is_empty() || id.len() > 64 {
        return Err(CheckpointError::Invalid(
            "a checkpoint id must be 1-64 bytes".into(),
        ));
    }
    if !id
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err(CheckpointError::Invalid(
            "a checkpoint id may only hold letters, digits, `-` and `_`".into(),
        ));
    }
    Ok(id)
}

/// Run `git` in the repository.
fn run_git(root: &Path, args: &[&str]) -> Result<String, CheckpointError> {
    run_git_with_env(root, args, &[])
}

/// Run `git` in the repository with extra environment variables.
fn run_git_with_env(
    root: &Path,
    args: &[&str],
    env: &[(&str, &str)],
) -> Result<String, CheckpointError> {
    let mut command = Command::new("git");
    command.current_dir(root);
    command.args(args);
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command
        .output()
        .map_err(|error| CheckpointError::Git(error.to_string()))?;
    if !output.status.success() {
        return Err(CheckpointError::CommandFailed {
            command: format!("git {}", args.join(" ")),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command as StdCommand;

    fn repository() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let run = |args: &[&str]| {
            let status = StdCommand::new("git")
                .current_dir(dir.path())
                .args(args)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run(&["init", "--quiet"]);
        run(&["config", "user.email", "phoenix@example.test"]);
        run(&["config", "user.name", "Phoenix"]);
        std::fs::write(dir.path().join("note.txt"), "first").unwrap();
        run(&["add", "."]);
        run(&["commit", "--quiet", "-m", "initial"]);
        dir
    }

    #[test]
    fn a_checkpoint_does_not_move_the_branch_or_the_working_tree() {
        let dir = repository();
        let store = CheckpointStore::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("note.txt"), "second").unwrap();

        let checkpoint = store.create("cp1", "before the risky edit").unwrap();
        assert_eq!(checkpoint.changed_files, vec!["note.txt".to_string()]);
        // The working tree is untouched.
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note.txt")).unwrap(),
            "second"
        );
        // The branch did not move.
        let head = run_git(dir.path(), &["rev-parse", "HEAD"]).unwrap();
        assert_eq!(head.trim(), checkpoint.parent.as_deref().unwrap());
        // The checkpoint is listed and reachable.
        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "cp1");
    }

    #[test]
    fn a_checkpoint_can_be_restored() {
        let dir = repository();
        let store = CheckpointStore::open(dir.path()).unwrap();
        let checkpoint = store.create("cp1", "before the edit").unwrap();
        std::fs::write(dir.path().join("note.txt"), "second").unwrap();

        store.restore("cp1").unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note.txt")).unwrap(),
            "first"
        );
        assert_eq!(checkpoint.id, "cp1");
    }

    #[test]
    fn an_unsafe_identifier_is_refused() {
        let dir = repository();
        let store = CheckpointStore::open(dir.path()).unwrap();
        assert!(store.create("../escape", "nope").is_err());
        assert!(store.create("with space", "nope").is_err());
    }

    #[test]
    fn a_directory_that_is_not_a_repository_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        // The test runner points TMP below the Phoenix workspace, which is itself a
        // git repository. `open` falls back to `git rev-parse --is-inside-work-tree`
        // when the directory has no `.git`, and git's repository discovery walks
        // upward from the working directory, so a bare temp directory was
        // misdetected as part of the workspace's repository and `open` succeeded.
        // Ceiling the discovery at the temp directory's parent: git still examines
        // the directory itself (which has no `.git`), but cannot find any repository
        // above it. The other checkpoint tests run `git init` inside their own
        // directories, so this ceiling never affects them.
        let ceiling = dir.path().parent().unwrap().to_string_lossy().to_string();
        std::env::set_var("GIT_CEILING_DIRECTORIES", &ceiling);
        let opened = CheckpointStore::open(dir.path());
        std::env::remove_var("GIT_CEILING_DIRECTORIES");
        assert!(opened.is_err());
    }
}
