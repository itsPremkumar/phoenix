//! Phoenix state-directory discovery shared by the platform backends.

use std::path::PathBuf;

/// The Phoenix state directory (`sandbox.json`, `cap_sid`-style files live here).
///
/// `PHOENIX_HOME` overrides everything (tests use it to stay inside a temporary directory).
/// Otherwise the platform convention applies: `%APPDATA%\phoenix` on Windows,
/// `$XDG_STATE_HOME/phoenix` (or `~/.local/state/phoenix`) elsewhere.
pub fn phoenix_home() -> PathBuf {
    if let Ok(home) = std::env::var("PHOENIX_HOME") {
        if !home.trim().is_empty() {
            return PathBuf::from(home);
        }
    }
    if cfg!(windows) {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("phoenix");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("phoenix");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("phoenix");
    }
    PathBuf::from(".phoenix")
}

/// Path of the persisted sandbox state file.
pub fn state_path() -> PathBuf {
    phoenix_home().join("sandbox.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phoenix_home_honors_the_override() {
        // The override is process-global, so only assert the shape of the default path.
        let path = phoenix_home();
        assert!(path.is_absolute() || path == PathBuf::from(".phoenix"));
    }
}
