use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use chrono::DateTime;

#[derive(Debug, Clone)]
pub struct WorktreeProvision {
    pub repo_root: PathBuf,
    pub branch: String,
    pub path: PathBuf,
    pub base_ref: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProvisionedWorktree {
    pub path: PathBuf,
    pub branch: String,
}

fn reject_linked_below(root: &Path, path: &Path) -> Result<()> {
    let Ok(relative) = path.strip_prefix(root) else {
        return Ok(());
    };
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                bail!(
                    "refusing to create a lane worktree through the link {}",
                    current.display()
                );
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(error).with_context(|| format!("inspect {}", current.display()));
            }
        }
    }
    Ok(())
}

pub fn provision_worktree(spec: &WorktreeProvision) -> Result<ProvisionedWorktree> {
    if spec.branch.trim().is_empty() {
        bail!("worktree branch must not be empty");
    }
    if !spec.repo_root.exists() {
        bail!("repo root does not exist: {}", spec.repo_root.display());
    }
    let base = spec.base_ref.as_deref().unwrap_or("HEAD");
    if spec.branch.starts_with('-') || base.starts_with('-') {
        bail!("worktree branch and base ref must not start with '-'");
    }
    if let Some(parent) = spec.path.parent() {
        reject_linked_below(&spec.repo_root, parent)?;
        fs::create_dir_all(parent)
            .with_context(|| format!("create worktree parent {}", parent.display()))?;
    }
    let output = Command::new("git")
        .current_dir(&spec.repo_root)
        .args([
            "worktree",
            "add",
            "-b",
            &spec.branch,
            "--",
            &spec.path.to_string_lossy(),
            base,
        ])
        .output()
        .context("git worktree add")?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        bail!(
            "git worktree add failed for branch {} at {}{}{}",
            spec.branch,
            spec.path.display(),
            if detail.is_empty() { "" } else { ": " },
            detail
        );
    }
    Ok(ProvisionedWorktree {
        path: spec.path.clone(),
        branch: spec.branch.clone(),
    })
}

pub fn remove_worktree_if_expired(
    worktree_path: &Path,
    ttl_secs: Option<u64>,
    stopped_at: Option<&str>,
) -> Result<()> {
    let Some(ttl) = ttl_secs else {
        return Ok(());
    };
    if !worktree_path.exists() {
        return Ok(());
    }
    if ttl > 0 {
        let Some(stopped) = stopped_at else {
            return Ok(());
        };
        let stopped_ts = DateTime::parse_from_rfc3339(stopped)
            .with_context(|| format!("parse stopped_at {stopped}"))?
            .timestamp() as u64;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if now.saturating_sub(stopped_ts) < ttl {
            return Ok(());
        }
    }

    let Some(details) = worktree_details(worktree_path) else {
        return Ok(());
    };
    if !is_managed_worktree(worktree_path, &details) {
        tracing::debug!(
            "skipped TTL cleanup of {}: git does not identify it as a managed worktree",
            worktree_path.display()
        );
        return Ok(());
    }

    let removed = Command::new("git")
        .current_dir(&details.repo_root)
        .args([
            "worktree",
            "remove",
            "--force",
            &worktree_path.to_string_lossy(),
        ])
        .status()
        .is_ok_and(|status| status.success());
    if !removed && worktree_path.exists() && is_managed_worktree(worktree_path, &details) {
        fs::remove_dir_all(worktree_path)
            .with_context(|| format!("remove worktree {}", worktree_path.display()))?;
    }
    if !removed {
        let _ = Command::new("git")
            .current_dir(&details.repo_root)
            .args(["worktree", "prune"])
            .status();
    }
    if let Some(branch) = details.branch.as_deref() {
        delete_lane_branch(&details.repo_root, branch);
    }
    Ok(())
}

struct WorktreeDetails {
    repo_root: PathBuf,
    branch: Option<String>,
    worktrees: Vec<PathBuf>,
}

fn worktree_details(worktree_path: &Path) -> Option<WorktreeDetails> {
    let listing = Command::new("git")
        .current_dir(worktree_path)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let listing = String::from_utf8_lossy(&listing.stdout);
    let worktrees: Vec<PathBuf> = listing
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect();
    let repo_root = worktrees.first().cloned()?;

    let branch = Command::new("git")
        .current_dir(worktree_path)
        .args(["symbolic-ref", "--quiet", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|branch| !branch.is_empty());

    Some(WorktreeDetails {
        repo_root,
        branch,
        worktrees,
    })
}

fn is_managed_worktree(worktree_path: &Path, details: &WorktreeDetails) -> bool {
    let Ok(candidate) = fs::canonicalize(worktree_path) else {
        return false;
    };
    let listed = details
        .worktrees
        .iter()
        .any(|path| fs::canonicalize(path).is_ok_and(|resolved| resolved == candidate));
    if !listed {
        return false;
    }
    let Ok(repo_root) = fs::canonicalize(&details.repo_root) else {
        return false;
    };
    let registrations = repo_root.join(".git").join("worktrees");
    let registration = fs::read_to_string(worktree_path.join(".git"))
        .ok()
        .and_then(|dot_git| {
            dot_git
                .lines()
                .find_map(|line| line.strip_prefix("gitdir: "))
                .map(str::trim)
                .filter(|gitdir| !gitdir.is_empty())
                .map(PathBuf::from)
        });
    let Some(registration) = registration else {
        return false;
    };
    let registration = if registration.is_absolute() {
        registration
    } else {
        worktree_path.join(registration)
    };
    fs::canonicalize(registration).is_ok_and(|resolved| resolved.starts_with(registrations))
}

fn delete_lane_branch(repo_root: &Path, branch: &str) {
    let output = Command::new("git")
        .current_dir(repo_root)
        .args(["branch", "-d", branch])
        .output();
    match output {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            tracing::debug!(
                "kept lane branch {branch} after worktree cleanup: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Err(err) => {
            tracing::debug!("could not delete lane branch {branch}: {err}");
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::Command;
    use tempfile::tempdir;

    pub(crate) fn init_repo(root: &Path) {
        assert!(
            Command::new("git")
                .args(["init", "-b", "main"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["config", "user.email", "lane@test"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["config", "user.name", "lane"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        fs::write(root.join("README"), "lane").unwrap();
        assert!(
            Command::new("git")
                .args(["add", "README"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["commit", "-m", "init"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
    }

    #[test]
    fn provision_and_ttl_zero_cleanup() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);
        let wt_path = dir.path().join("wt-lane");
        let provisioned = provision_worktree(&WorktreeProvision {
            repo_root: repo,
            branch: "codex/lane-test".into(),
            path: wt_path.clone(),
            base_ref: Some("main".into()),
        })
        .unwrap();
        assert!(provisioned.path.is_dir());
        assert!(wt_path.join("README").is_file());

        remove_worktree_if_expired(&wt_path, Some(0), Some("2020-01-01T00:00:00Z")).unwrap();
        assert!(
            !wt_path.exists(),
            "TTL 0 should remove worktree immediately"
        );
    }

    #[cfg(unix)]
    #[test]
    fn provision_refuses_a_linked_lanes_directory_under_the_repo() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(repo.join(".codewhale")).unwrap();
        init_repo(&repo);
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join(".codewhale").join("lanes")).unwrap();

        let error = provision_worktree(&WorktreeProvision {
            repo_root: repo.clone(),
            branch: "codex/lane-linked".into(),
            path: repo.join(".codewhale").join("lanes").join("lane-1"),
            base_ref: Some("main".into()),
        })
        .expect_err("a linked lanes directory must be refused");
        assert!(format!("{error:#}").contains("link"), "{error:#}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn provision_refuses_option_shaped_base_ref() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);
        let wt_path = dir.path().join("nested").join("wt-lane");
        let err = provision_worktree(&WorktreeProvision {
            repo_root: repo.clone(),
            branch: "codex/lane-opt".into(),
            path: wt_path.clone(),
            base_ref: Some("--lock".into()),
        })
        .expect_err("option-shaped base ref must be refused");
        assert!(
            err.to_string().contains("must not start with '-'"),
            "{err:#}"
        );
        assert!(!wt_path.exists());
        assert!(!dir.path().join("nested").exists(), "nothing created");
        assert!(!branch_exists(&repo, "codex/lane-opt"));
        let list = Command::new("git")
            .current_dir(&repo)
            .args(["worktree", "list", "--porcelain"])
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&list.stdout).contains("locked"));
    }

    #[test]
    fn provision_accepts_a_path_that_looks_like_an_option() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);
        let provisioned = provision_worktree(&WorktreeProvision {
            repo_root: repo.clone(),
            branch: "codex/lane-dash-path".into(),
            path: PathBuf::from("--detach"),
            base_ref: Some("main".into()),
        })
        .unwrap();
        assert!(repo.join("--detach").join("README").is_file());
        assert!(branch_exists(&repo, "codex/lane-dash-path"));
        drop(provisioned);
    }

    fn branch_exists(repo: &Path, branch: &str) -> bool {
        Command::new("git")
            .current_dir(repo)
            .args(["rev-parse", "--verify", "--quiet", branch])
            .status()
            .unwrap()
            .success()
    }

    #[test]
    fn expired_cleanup_deletes_the_branch_so_the_lane_name_is_reusable() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);

        let wt_path = dir.path().join("wt-lane");
        let spec = WorktreeProvision {
            repo_root: repo.clone(),
            branch: "codex/reused-name".into(),
            path: wt_path.clone(),
            base_ref: Some("main".into()),
        };
        provision_worktree(&spec).unwrap();
        assert!(branch_exists(&repo, "codex/reused-name"));

        remove_worktree_if_expired(&wt_path, Some(0), Some("2020-01-01T00:00:00Z")).unwrap();
        assert!(!wt_path.exists());
        assert!(
            !branch_exists(&repo, "codex/reused-name"),
            "an unused lane branch must not outlive its worktree"
        );

        provision_worktree(&spec).expect("re-provisioning the same lane name must succeed");
        assert!(wt_path.join("README").is_file());
    }

    #[test]
    fn expired_cleanup_keeps_a_branch_with_unmerged_work() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);

        let wt_path = dir.path().join("wt-lane");
        provision_worktree(&WorktreeProvision {
            repo_root: repo.clone(),
            branch: "codex/has-work".into(),
            path: wt_path.clone(),
            base_ref: Some("main".into()),
        })
        .unwrap();

        fs::write(wt_path.join("work.txt"), "unmerged").unwrap();
        for args in [
            vec!["add", "work.txt"],
            vec!["commit", "-m", "lane work worth keeping"],
        ] {
            assert!(
                Command::new("git")
                    .args(&args)
                    .current_dir(&wt_path)
                    .status()
                    .unwrap()
                    .success()
            );
        }

        remove_worktree_if_expired(&wt_path, Some(0), Some("2020-01-01T00:00:00Z")).unwrap();
        assert!(!wt_path.exists(), "the worktree directory is disposable");
        assert!(
            branch_exists(&repo, "codex/has-work"),
            "a branch with unmerged commits must survive worktree cleanup"
        );
    }

    #[test]
    fn ttl_cleanup_never_deletes_a_plain_directory() {
        let dir = tempdir().unwrap();
        let precious = dir.path().join("not-a-worktree");
        fs::create_dir_all(precious.join("nested")).unwrap();
        fs::write(precious.join("nested/keep.txt"), "keep").unwrap();

        remove_worktree_if_expired(&precious, Some(0), Some("2020-01-01T00:00:00Z")).unwrap();
        assert!(
            precious.exists(),
            "git cannot identify this path as a managed worktree, so cleanup must do nothing"
        );
        assert_eq!(
            fs::read_to_string(precious.join("nested/keep.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn ttl_cleanup_never_deletes_inside_an_unrelated_repository() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);
        let precious = repo.join("src");
        fs::create_dir_all(&precious).unwrap();
        fs::write(precious.join("keep.txt"), "keep").unwrap();

        remove_worktree_if_expired(&precious, Some(0), Some("2020-01-01T00:00:00Z")).unwrap();
        assert!(
            precious.exists(),
            "a subdirectory of an unrelated repo is not a managed worktree"
        );
        assert!(precious.join("keep.txt").exists());
    }

    #[test]
    fn ttl_cleanup_never_deletes_a_repository_root() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);

        remove_worktree_if_expired(&repo, Some(0), Some("2020-01-01T00:00:00Z")).unwrap();
        assert!(
            repo.exists(),
            "a repository root must never be recursively deleted by TTL cleanup"
        );
        assert!(repo.join(".git").exists());
    }

    #[test]
    fn ttl_cleanup_leaves_a_path_swapped_after_provisioning_intact() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);
        let wt_path = dir.path().join("wt-lane");
        provision_worktree(&WorktreeProvision {
            repo_root: repo,
            branch: "codex/swapped".into(),
            path: wt_path.clone(),
            base_ref: Some("main".into()),
        })
        .unwrap();

        fs::remove_dir_all(&wt_path).unwrap();
        fs::create_dir_all(&wt_path).unwrap();
        fs::write(wt_path.join("keep.txt"), "keep").unwrap();

        remove_worktree_if_expired(&wt_path, Some(0), Some("2020-01-01T00:00:00Z")).unwrap();
        assert!(
            wt_path.exists(),
            "the replacement directory is not the identified worktree and must survive"
        );
        assert!(wt_path.join("keep.txt").exists());
    }

    #[test]
    fn managed_identity_holds_for_a_real_worktree_and_fails_after_a_swap() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        init_repo(&repo);
        let wt_path = dir.path().join("wt-lane");
        provision_worktree(&WorktreeProvision {
            repo_root: repo.clone(),
            branch: "codex/identity".into(),
            path: wt_path.clone(),
            base_ref: Some("main".into()),
        })
        .unwrap();

        let details = worktree_details(&wt_path).expect("a provisioned worktree identifies itself");
        assert!(is_managed_worktree(&wt_path, &details));

        fs::remove_dir_all(&wt_path).unwrap();
        fs::create_dir_all(&wt_path).unwrap();
        fs::write(wt_path.join("keep.txt"), "keep").unwrap();
        assert!(
            !is_managed_worktree(&wt_path, &details),
            "a swapped directory no longer resolves to the identified worktree"
        );
    }
}
