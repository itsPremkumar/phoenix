//! Local shim for the tiny slice of the upstream config/paths crates that
//! this port needs: resolving the product home directory and ensuring a state
//! subdirectory exists (the only two call sites are in [`crate::registry`]).
//!
//! Semantics mirror the source implementation:
//! - `$CODEWHALE_HOME` wins when set (trimmed; `~` expanded; must be
//!   absolute), otherwise `<user home>/.codewhale`. `HOME` is preferred over
//!   `USERPROFILE`, then the Windows `HOMEDRIVE`+`HOMEPATH` pair, then the
//!   platform resolver. Only an absolute candidate is a home.
//! - `ensure_state_dir` validates the subdir (no empty/absolute/`..`
//!   components) and creates it under the home.
//!
//! Deliberate deviation: the upstream write-path also relocates a legacy
//! `~/.deepseek/<subdir>` tree on first creation. That migration is
//! product-specific history from the source project and is not reproduced
//! here; the shim always creates the directory under the primary home.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};

/// Canonical app directory name under the user home (source product layout).
const APP_DIR: &str = ".codewhale";

/// Resolve the canonical product home directory.
pub fn codewhale_home() -> Result<PathBuf> {
    if let Some(home) = home_override()? {
        return Ok(home);
    }
    user_home()
        .map(|home| home.join(APP_DIR))
        .context("failed to resolve home directory")
}

/// Ensure a state subdirectory exists under the product home, creating it if
/// necessary, and return its path.
pub fn ensure_state_dir(subdir: &str) -> Result<PathBuf> {
    ensure_safe_state_subdir(subdir)?;
    let dir = codewhale_home()?.join(subdir);
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create state directory {}", dir.display()))?;
    Ok(dir)
}

/// The explicit `$CODEWHALE_HOME` override, `~`-expanded and required to be
/// absolute.
fn home_override() -> Result<Option<PathBuf>> {
    let Some(path) = path_env("CODEWHALE_HOME") else {
        return Ok(None);
    };
    let expanded = expand_tilde(path)?;
    if !expanded.is_absolute() {
        bail!(
            "CODEWHALE_HOME must be an absolute path, got {}",
            expanded.display()
        );
    }
    Ok(Some(expanded))
}

/// Expand a leading `~` (with or without a separator) against the user home.
fn expand_tilde(path: PathBuf) -> Result<PathBuf> {
    let Some(text) = path.to_str() else {
        return Ok(path);
    };
    if text == "~" {
        return user_home()
            .context("CODEWHALE_HOME uses '~', but the user home directory could not be resolved");
    }
    if let Some(suffix) = text.strip_prefix('~')
        && (suffix.starts_with('/') || suffix.starts_with('\\'))
    {
        let mut home = user_home().context(
            "CODEWHALE_HOME uses '~', but the user home directory could not be resolved",
        )?;
        let suffix = suffix.trim_start_matches(['/', '\\']);
        if !suffix.is_empty() {
            home.push(suffix);
        }
        return Ok(home);
    }
    Ok(path)
}

/// Resolve the user's platform home, preferring `HOME` before `USERPROFILE`;
/// on Windows also try `HOMEDRIVE`+`HOMEPATH` and the platform resolver.
/// Only an absolute candidate is a home.
fn user_home() -> Option<PathBuf> {
    if let Some(home) = path_env("HOME") {
        return home.is_absolute().then_some(home);
    }
    path_env("USERPROFILE")
        .filter(|path| path.is_absolute())
        .or_else(windows_home_from_environment)
        .or_else(dirs::home_dir)
        .filter(|path| path.is_absolute())
}

#[cfg(windows)]
fn windows_home_from_environment() -> Option<PathBuf> {
    let mut path = path_env("HOMEDRIVE")?;
    path.push(path_env("HOMEPATH")?);
    (!path.as_os_str().is_empty()).then_some(path)
}

#[cfg(not(windows))]
fn windows_home_from_environment() -> Option<PathBuf> {
    None
}

/// Read an optional path environment variable; empty and whitespace-only
/// values are treated as unset.
fn path_env(name: &str) -> Option<PathBuf> {
    let value = std::env::var_os(name)?;
    if value.is_empty() {
        return None;
    }
    match value.to_str() {
        Some(value) => {
            let value = value.trim();
            (!value.is_empty()).then(|| PathBuf::from(value))
        }
        None => Some(PathBuf::from(value)),
    }
}

/// Reject state subdirs that could escape the state root via path injection.
fn ensure_safe_state_subdir(subdir: &str) -> Result<()> {
    if subdir.is_empty() {
        bail!("state subdir must not be empty");
    }
    let path = std::path::Path::new(subdir);
    if path.is_absolute() {
        bail!("state subdir must not be an absolute path: {subdir}");
    }
    if path.components().any(|c| {
        matches!(
            c,
            std::path::Component::RootDir | std::path::Component::Prefix(_)
        )
    }) {
        bail!("state subdir must not contain a root or prefix: {subdir}");
    }
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        bail!("state subdir must not contain parent-dir (..) components: {subdir}");
    }
    Ok(())
}
