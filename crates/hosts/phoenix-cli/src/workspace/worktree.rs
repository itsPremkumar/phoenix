//! `phoenix worktree` — thin wrapper over `git worktree`.

use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use std::process::Command;

pub fn create(name: &str, path: Option<PathBuf>) -> Result<()> {
    if name.is_empty() || name.contains(['/', '\\']) {
        bail!("worktree name must be a simple identifier");
    }
    let target = path.unwrap_or_else(|| PathBuf::from(format!(".phoenix-worktrees/{name}")));
    let status = Command::new("git")
        .args(["worktree", "add", "-b", name])
        .arg(&target)
        .status()
        .context("cannot invoke git")?;
    if !status.success() {
        bail!("git worktree add failed");
    }
    println!("created worktree `{name}` at {}", target.display());
    Ok(())
}

/// Create a worktree for a single run and return its path.
///
/// The worktree lives under the system temp directory so a failed run never leaves a
/// checkout behind in the repository.
pub fn create_for_run(name: &str) -> Result<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\']) {
        bail!("worktree name must be a simple identifier");
    }
    let target = std::env::temp_dir().join(format!("phoenix-worktree-{name}"));
    if target.exists() {
        let _ = std::fs::remove_dir_all(&target);
    }
    let status = Command::new("git")
        .args(["worktree", "add", "--detach"])
        .arg(&target)
        .status()
        .context("cannot invoke git")?;
    if !status.success() {
        bail!("git worktree add failed");
    }
    Ok(target)
}

pub fn list() -> Result<()> {
    let output = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .output()
        .context("cannot invoke git")?;
    if !output.status.success() {
        bail!("git worktree list failed");
    }
    print!("{}", String::from_utf8_lossy(&output.stdout));
    Ok(())
}

pub fn remove(name: &str, force: bool) -> Result<()> {
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(name);
    let status = Command::new("git")
        .args(&args)
        .status()
        .context("cannot invoke git")?;
    if !status.success() {
        bail!("git worktree remove failed (try --force)");
    }
    println!("removed worktree `{name}`");
    Ok(())
}
