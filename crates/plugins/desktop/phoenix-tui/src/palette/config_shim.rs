//! Local shim for the tiny slice of the upstream config/paths crates that
//! this port needs: resolving the product home directory (the single call
//! site is [`crate::palette::user_theme::user_themes_dir`]).
//!
//! Semantics mirror the source implementation: `$CODEWHALE_HOME` wins when
//! set (trimmed; `~` expanded; must be absolute), otherwise
//! `<user home>/.codewhale`. `HOME` is preferred over `USERPROFILE`, then the
//! Windows `HOMEDRIVE`+`HOMEPATH` pair, then the platform resolver. Only an
//! absolute candidate is a home.

use std::path::PathBuf;

/// Canonical app directory name under the user home (source product layout).
const APP_DIR: &str = ".codewhale";

/// Resolve the canonical product home directory. Errors carry the reason as
/// a plain message, matching this crate's `Result<_, String>` surface.
pub fn codewhale_home() -> Result<PathBuf, String> {
    if let Some(path) = path_env("CODEWHALE_HOME") {
        let expanded = expand_tilde(path)?;
        if expanded.is_absolute() {
            return Ok(expanded);
        }
        return Err(format!(
            "CODEWHALE_HOME must be an absolute path, got {}",
            expanded.display()
        ));
    }
    user_home()
        .map(|home| home.join(APP_DIR))
        .ok_or_else(|| "failed to resolve home directory".to_string())
}

/// Expand a leading `~` (with or without a separator) against the user home.
/// Non-UTF-8 paths are passed through untouched.
fn expand_tilde(path: PathBuf) -> Result<PathBuf, String> {
    let Some(text) = path.to_str() else {
        return Ok(path);
    };
    if text == "~" {
        return user_home().ok_or_else(|| {
            "CODEWHALE_HOME uses '~', but the user home directory could not be resolved"
                .to_string()
        });
    }
    if let Some(suffix) = text.strip_prefix('~')
        && (suffix.starts_with('/') || suffix.starts_with('\\'))
    {
        let mut home = user_home().ok_or_else(|| {
            "CODEWHALE_HOME uses '~', but the user home directory could not be resolved"
                .to_string()
        })?;
        let suffix = suffix.trim_start_matches(['/', '\\']);
        if !suffix.is_empty() {
            home.push(suffix);
        }
        return Ok(home);
    }
    Ok(PathBuf::from(text))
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
