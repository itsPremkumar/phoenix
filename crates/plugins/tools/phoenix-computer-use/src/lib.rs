#![forbid(unsafe_code)]
//! Computer use for Phoenix agents.
//!
//! The plugin owns a [`backend::DesktopBackend`] trait. The production
//! implementation drives the external `computer-use` desktop driver over its
//! newline-delimited JSON protocol; the in-memory test implementation drives a
//! scripted desktop. Policy, limits and model choice are typed settings, and
//! the only surface the model sees is one tool family: `computer_observe` /
//! `computer_act`.
//!
//! The canonical settings owner is `phoenix-config` (`tools.computer_use.*`).
//! [`ComputerUseSettings`] mirrors that section with serde defaults so this
//! crate can be used and tested before the host wiring lands.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub mod backend;
pub mod error;
pub mod plugin;
pub mod policy;
pub mod protocol;
pub mod router;
pub mod session;
pub mod tools;

pub use backend::{
    ActionResult, CapabilityState, DesktopBackend, DoctorReport, Observation, UnavailableBackend,
};
pub use error::{ComputerError, ToolErrorCode};
pub use plugin::ComputerUsePlugin;
pub use policy::{ActionPolicy, ActionVerb, ComputerAction, Target};
pub use protocol::DisplayInfo;
pub use session::{BoundedText, Limits, Screenshot};

/// Default bound on the decoded screenshot bytes kept from an observation.
pub const DEFAULT_MAX_SCREENSHOT_BYTES: usize = 4 * 1024 * 1024;
/// Default bound on the accessibility-tree nodes kept from an observation.
pub const DEFAULT_MAX_TREE_NODES: usize = 4000;
/// Default bound on the accessibility-tree depth kept from an observation.
pub const DEFAULT_MAX_TREE_DEPTH: usize = 12;
/// Default number of actions allowed per rolling second.
pub const DEFAULT_ACTION_RATE_LIMIT: u32 = 10;
/// Default hard deadline for one driver request.
pub const DEFAULT_PER_ACTION_DEADLINE_MS: u64 = 30_000;
/// Default idle lifetime of a driver session before it is closed.
pub const DEFAULT_SESSION_IDLE_TIMEOUT_S: u64 = 900;

/// The backend that serves the tool family.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    /// The external `computer-use` process.
    #[default]
    Native,
    /// The deterministic in-memory desktop, for tests only.
    Fake,
}

/// `tools.computer_use.*` settings, all optional with documented defaults.
///
/// `enabled` is `false` by default and an empty `allowlist` denies every app,
/// so an unconfigured plugin can observe and act on nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComputerUseSettings {
    /// Whether the tool family is active.
    pub enabled: bool,
    /// Path or `PATH` name of the `computer-use` binary. Empty is
    /// "not configured".
    pub binary: String,
    /// Apps the model may observe or act on. Empty denies everything.
    pub allowlist: Vec<String>,
    /// GUI model id resolved through the model catalog. Empty means unset.
    pub model: String,
    /// Which backend serves the tool family.
    pub backend: BackendKind,
    /// Decoded screenshot byte bound.
    pub max_screenshot_bytes: usize,
    /// Accessibility-tree node bound.
    pub max_tree_nodes: usize,
    /// Accessibility-tree depth bound.
    pub max_tree_depth: usize,
    /// Mutating actions allowed per rolling second. Zero denies every action.
    pub action_rate_limit: u32,
    /// Hard deadline for one driver request, in milliseconds.
    pub per_action_deadline_ms: u64,
    /// Idle lifetime of a driver session, in seconds. Zero disables expiry.
    pub session_idle_timeout_s: u64,
}

impl Default for ComputerUseSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            binary: String::new(),
            allowlist: Vec::new(),
            model: String::new(),
            backend: BackendKind::default(),
            max_screenshot_bytes: DEFAULT_MAX_SCREENSHOT_BYTES,
            max_tree_nodes: DEFAULT_MAX_TREE_NODES,
            max_tree_depth: DEFAULT_MAX_TREE_DEPTH,
            action_rate_limit: DEFAULT_ACTION_RATE_LIMIT,
            per_action_deadline_ms: DEFAULT_PER_ACTION_DEADLINE_MS,
            session_idle_timeout_s: DEFAULT_SESSION_IDLE_TIMEOUT_S,
        }
    }
}

impl ComputerUseSettings {
    /// The observation and deadline bounds described by these settings.
    #[must_use]
    pub fn limits(&self) -> Limits {
        Limits::from_settings(self)
    }

    /// The allowlist and rate limit described by these settings.
    #[must_use]
    pub fn policy(&self) -> ActionPolicy {
        ActionPolicy::from_settings(self)
    }

    /// Resolve the configured binary to a file.
    ///
    /// # Errors
    ///
    /// Returns [`ComputerError::NotConfigured`] when no binary is set and
    /// [`ComputerError::NotInstalled`] when it cannot be found as a file or on
    /// `PATH`.
    pub fn resolve_binary(&self) -> Result<PathBuf, ComputerError> {
        let configured = self.binary.trim();
        if configured.is_empty() {
            return Err(ComputerError::NotConfigured);
        }
        let candidate = PathBuf::from(configured);
        let looks_like_path = candidate.is_absolute() || candidate.components().count() > 1;
        if looks_like_path {
            return if candidate.is_file() {
                Ok(candidate)
            } else {
                Err(ComputerError::NotInstalled {
                    binary: configured.to_owned(),
                })
            };
        }
        search_path(configured).ok_or_else(|| ComputerError::NotInstalled {
            binary: configured.to_owned(),
        })
    }
}

/// Find `name` (or its platform executable name) on `PATH`.
fn search_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let mut names = vec![name.to_owned()];
    let executable = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if !names.contains(&executable) {
        names.push(executable);
    }
    for directory in std::env::split_paths(&path) {
        for candidate in &names {
            let full = directory.join(candidate);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computer_use_defaults_are_off_and_parse() {
        let settings: ComputerUseSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings, ComputerUseSettings::default());
        assert!(!settings.enabled, "computer use is opt-in");
        assert_eq!(settings.binary, "");
        assert!(settings.allowlist.is_empty(), "no allowlist allows nothing");
        assert_eq!(settings.model, "");
        assert_eq!(settings.backend, BackendKind::Native);
        assert_eq!(settings.max_screenshot_bytes, DEFAULT_MAX_SCREENSHOT_BYTES);
        assert_eq!(settings.max_tree_nodes, DEFAULT_MAX_TREE_NODES);
        assert_eq!(settings.max_tree_depth, DEFAULT_MAX_TREE_DEPTH);
        assert_eq!(settings.action_rate_limit, DEFAULT_ACTION_RATE_LIMIT);
        assert_eq!(
            settings.per_action_deadline_ms,
            DEFAULT_PER_ACTION_DEADLINE_MS
        );
        assert_eq!(
            settings.session_idle_timeout_s,
            DEFAULT_SESSION_IDLE_TIMEOUT_S
        );
    }

    #[test]
    fn every_setting_can_be_overridden_from_a_document() {
        let settings: ComputerUseSettings = serde_json::from_value(serde_json::json!({
            "enabled": true,
            "binary": "C:/tools/computer-use.exe",
            "allowlist": ["notepad.exe"],
            "model": "ui-tars-1.5-7b",
            "backend": "fake",
            "max_screenshot_bytes": 1024,
            "max_tree_nodes": 10,
            "max_tree_depth": 3,
            "action_rate_limit": 2,
            "per_action_deadline_ms": 500,
            "session_idle_timeout_s": 60,
        }))
        .unwrap();
        assert!(settings.enabled);
        assert_eq!(settings.binary, "C:/tools/computer-use.exe");
        assert_eq!(settings.allowlist, ["notepad.exe"]);
        assert_eq!(settings.model, "ui-tars-1.5-7b");
        assert_eq!(settings.backend, BackendKind::Fake);
        assert_eq!(settings.max_screenshot_bytes, 1024);
        assert_eq!(settings.max_tree_nodes, 10);
        assert_eq!(settings.max_tree_depth, 3);
        assert_eq!(settings.action_rate_limit, 2);
        assert_eq!(settings.per_action_deadline_ms, 500);
        assert_eq!(settings.session_idle_timeout_s, 60);
    }

    #[test]
    fn an_empty_binary_is_not_configured() {
        let settings = ComputerUseSettings::default();
        assert!(matches!(
            settings.resolve_binary(),
            Err(ComputerError::NotConfigured)
        ));
    }

    #[test]
    fn a_missing_binary_is_not_installed() {
        let settings = ComputerUseSettings {
            binary: "phoenix-definitely-missing-computer-use-binary".into(),
            ..ComputerUseSettings::default()
        };
        assert!(matches!(
            settings.resolve_binary(),
            Err(ComputerError::NotInstalled { .. })
        ));
    }

    #[test]
    fn an_existing_path_resolves_to_itself() {
        let current = std::env::current_exe().unwrap();
        let settings = ComputerUseSettings {
            binary: current.display().to_string(),
            ..ComputerUseSettings::default()
        };
        assert_eq!(settings.resolve_binary().unwrap(), current);
    }
}
