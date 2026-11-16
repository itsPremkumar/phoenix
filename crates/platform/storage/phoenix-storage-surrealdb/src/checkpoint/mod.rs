use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

pub const CHECKPOINT_REF_PREFIX: &str = "refs/phoenix-checkpoints/";

static INDEX_SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Debug, thiserror::Error)]
pub enum CheckpointError {
    #[error("cannot invoke git: {0}")]
    Git(String),
    #[error("git {command} failed: {message}")]
    CommandFailed { command: String, message: String },
    #[error("`{0}` is not inside a git repository")]
    NotARepository(String),
    #[error("invalid checkpoint request: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: String,
    pub commit: String,
    pub tree: String,
    pub parent: Option<String>,
    pub message: String,
    pub changed_files: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CheckpointStore {
    root: PathBuf,
}

impl CheckpointStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, CheckpointError> {
        let root = root.into();
        if !root.join(".git").exists() {
            let inside = run_git(&root, &["rev-parse", "--is-inside-work-tree"])?;
            if inside.trim() != "true" {
                return Err(CheckpointError::NotARepository(root.display().to_string()));
            }
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn create(&self, id: &str, message: &str) -> Result<Checkpoint, CheckpointError> {
        let id = validate_id(id)?;
        if message.len() > 512 {
            return Err(CheckpointError::Invalid(
                "the checkpoint message must be at most 512 bytes".into(),
            ));
        }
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

    pub fn diff(&self, id: &str) -> Result<String, CheckpointError> {
        let checkpoint = self.get(id)?;
        let output = run_git(&self.root, &["diff", checkpoint.commit.as_str()])?;
        Ok(output)
    }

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

    pub fn remove(&self, id: &str) -> Result<(), CheckpointError> {
        let id = validate_id(id)?;
        run_git(
            &self.root,
            &["update-ref", "-d", &format!("{CHECKPOINT_REF_PREFIX}{id}")],
        )?;
        Ok(())
    }
}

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

fn run_git(root: &Path, args: &[&str]) -> Result<String, CheckpointError> {
    run_git_with_env(root, args, &[])
}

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
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note.txt")).unwrap(),
            "second"
        );
        let head = run_git(dir.path(), &["rev-parse", "HEAD"]).unwrap();
        assert_eq!(head.trim(), checkpoint.parent.as_deref().unwrap());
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
        let ceiling = dir.path().parent().unwrap().to_string_lossy().to_string();
        std::env::set_var("GIT_CEILING_DIRECTORIES", &ceiling);
        let opened = CheckpointStore::open(dir.path());
        std::env::remove_var("GIT_CEILING_DIRECTORIES");
        assert!(opened.is_err());
    }
}
