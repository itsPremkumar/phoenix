//! Local shim for the tiny slice of the upstream config/paths crates that
//! this port needs: resolving the product home directory and ensuring a state
//! subdirectory exists (the only two call sites are in [`crate::registry`]).
//!
//! The home resolution is the workspace-canonical
//! [`phoenix_agent_types::platform::dirs::codewhale_home`] — the byte-identical
//! copy that used to live here (and in `phoenix-tui`) moved there so the rules
//! and messages cannot drift apart. This shim keeps the crate's `anyhow`
//! surface and its own state-directory creation.
//!
//! Deliberate deviation from the upstream write-path (unchanged): the upstream
//! also relocates a legacy `~/.deepseek/<subdir>` tree on first creation. That
//! migration is product-specific history from the source project and is not
//! reproduced here; the shim always creates the directory under the primary
//! home.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};

/// Resolve the canonical product home directory.
pub fn codewhale_home() -> Result<PathBuf> {
    phoenix_agent_types::platform::dirs::codewhale_home().map_err(anyhow::Error::msg)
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
