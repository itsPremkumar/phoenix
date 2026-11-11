//! `phoenix checkpoint` — take, inspect and restore git shadow checkpoints.
//!
//! A checkpoint records the working tree on a dedicated ref. It does not move the branch,
//! it does not stage anything, and it leaves the working tree exactly as it was.

use anyhow::{bail, Context, Result};
use phoenix_storage_surrealdb::checkpoint::CheckpointStore;
use std::path::PathBuf;

pub fn create(root: &PathBuf, id: &str, message: &str) -> Result<()> {
    let store =
        CheckpointStore::open(root.clone()).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let checkpoint = store
        .create(id, message)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    println!(
        "checkpoint {} at {} ({} file(s) changed)",
        checkpoint.id,
        checkpoint.commit,
        checkpoint.changed_files.len()
    );
    Ok(())
}

pub fn list(root: &PathBuf, json: bool) -> Result<()> {
    let store =
        CheckpointStore::open(root.clone()).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let checkpoints = store
        .list()
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    if json {
        for checkpoint in &checkpoints {
            println!("{}", serde_json::to_string(checkpoint)?);
        }
        return Ok(());
    }
    if checkpoints.is_empty() {
        println!("no checkpoint was taken");
        return Ok(());
    }
    for checkpoint in &checkpoints {
        println!(
            "{}  {}  {}  {}",
            checkpoint.id,
            checkpoint.commit,
            checkpoint.message,
            checkpoint.changed_files.len()
        );
    }
    Ok(())
}

pub fn diff(root: &PathBuf, id: &str) -> Result<()> {
    let store =
        CheckpointStore::open(root.clone()).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let text = store
        .diff(id)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    if text.trim().is_empty() {
        println!("no difference against checkpoint {id}");
        return Ok(());
    }
    print!("{text}");
    Ok(())
}

pub fn restore(root: &PathBuf, id: &str) -> Result<()> {
    let store =
        CheckpointStore::open(root.clone()).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let changed = store
        .restore(id)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    println!("restored checkpoint {id}");
    for line in changed {
        println!("  {line}");
    }
    Ok(())
}

/// The repository the checkpoints belong to: the current working directory.
pub fn current_root() -> Result<PathBuf> {
    let root = std::env::current_dir().context("cannot read the current directory")?;
    if !root.join(".git").exists() {
        bail!("{} is not inside a git repository", root.display());
    }
    Ok(root)
}
