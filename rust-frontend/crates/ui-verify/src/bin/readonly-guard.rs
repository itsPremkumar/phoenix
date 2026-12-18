//! Fails when a guarded read-only path changed since the baseline snapshot.
//!
//! The guarded paths come from `[readonly]` in the UI configuration; the
//! baseline path is passed on the command line. Exit codes: 0 clean,
//! 1 violations, 2 configuration or environment error.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::Parser;
use ui_core::config::{ConfigError, UiConfig};
use ui_verify::DEFAULT_CONFIG_PATH;
use ui_verify::readonly::{ReadonlyCheck, evaluate_status};

/// Compare `git status` for read-only paths against a baseline snapshot.
#[derive(Debug, Parser)]
#[command(
    name = "readonly-guard",
    about = "Fail when a read-only path changed since the baseline snapshot"
)]
struct Args {
    /// Path to the UI configuration file.
    #[arg(long, default_value = DEFAULT_CONFIG_PATH)]
    config: PathBuf,
    /// Baseline snapshot of pre-existing `git status --porcelain` entries.
    #[arg(long)]
    baseline: PathBuf,
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("readonly-guard: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let args = Args::parse();
    let config = UiConfig::load(&args.config)?;
    config.validate()?;
    if config.readonly.paths.is_empty() {
        return Err(ConfigError::Validation {
            field: "readonly.paths".to_owned(),
            message: "must not be empty".to_owned(),
        }
        .into());
    }
    let baseline = std::fs::read_to_string(&args.baseline).map_err(|source| {
        io::Error::new(
            source.kind(),
            format!(
                "failed to read baseline `{}`: {source}",
                args.baseline.display()
            ),
        )
    })?;
    let root = repository_root()?;
    let porcelain = git_status(&root, &config.readonly.paths)?;
    match evaluate_status(&config.readonly.paths, &porcelain, &baseline) {
        ReadonlyCheck::Clean => {
            println!("readonly-guard: clean");
            Ok(ExitCode::SUCCESS)
        }
        ReadonlyCheck::Violations(paths) => {
            for path in &paths {
                println!("{path}");
            }
            eprintln!(
                "readonly-guard: {} guarded path(s) changed since the baseline",
                paths.len()
            );
            Ok(ExitCode::from(1))
        }
    }
}

/// Repository root reported by git for the current directory.
fn repository_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git rev-parse failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
        .into());
    }
    let root = String::from_utf8(output.stdout)?;
    Ok(PathBuf::from(root.trim()))
}

/// Porcelain status for `paths`, run from the repository root.
fn git_status(root: &Path, paths: &[String]) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["status", "--porcelain", "--"])
        .args(paths)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git status failed in `{}`: {}",
            root.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
        .into());
    }
    Ok(String::from_utf8(output.stdout)?)
}
