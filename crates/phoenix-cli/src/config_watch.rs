//! The configuration watcher.
//!
//! A configuration file that needs a restart to take effect is a configuration file that
//! gets edited wrong. The operator changes the model, saves, and waits for the process to
//! come back — and in the meantime the agent keeps running on the old setting.
//!
//! The watcher polls the file's modification time and, when it changes, re-reads and
//! re-validates the configuration. A configuration that no longer parses, or that no
//! longer validates, is **refused**: the previous one stays in force and the error is
//! reported. A half-applied configuration is worse than a stale one.
//!
//! # What is applied live
//!
//! | Setting | When it takes effect |
//! |---------|----------------------|
//! | the brain files | the next turn (they were always read per turn) |
//! | the command catalog | the next turn (always read per turn) |
//! | the skills | the next turn (always discovered per turn) |
//! | the approval policy | the next turn |
//! | the memory retrieval settings | the next turn |
//! | the model and the providers | the next **process** — a new router is a new set of connections |
//!
//! The last row is the honest one. Swapping the model router means replacing the set of
//! live provider connections, and the agent's router is held for the length of a run.
//! The watcher says so rather than pretending.

use std::path::{Path, PathBuf};
use std::time::Duration;

use phoenix_config::{Config, ConfigError, ConfigLoadOptions, LiveConfig};
use tokio::sync::RwLock;

/// What changed between two configurations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigDiff {
    /// The sections that differ, by name.
    pub changed: Vec<String>,
}

impl ConfigDiff {
    /// Whether anything changed.
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty()
    }
}

/// The watcher.
pub struct ConfigWatcher {
    path: PathBuf,
    live: std::sync::Arc<LiveConfig>,
    interval: Duration,
}

impl ConfigWatcher {
    /// A watcher for a configuration file.
    pub fn new(path: PathBuf, live: std::sync::Arc<LiveConfig>) -> Self {
        Self {
            path,
            live,
            interval: Duration::from_secs(2),
        }
    }

    /// The file the watcher watches.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read the configuration once and apply it, if it is valid.
    ///
    /// The result says what happened, so the caller can report it.
    pub async fn reload_once(&self) -> Result<ConfigDiff, ConfigError> {
        let options = ConfigLoadOptions {
            ignore_user_config: false,
            ..Default::default()
        };
        let candidate = Config::load_with_options(options)?;
        // The candidate is validated before it is put in force: a configuration that
        // parses but is inconsistent is as broken as one that does not parse.
        let errors = candidate.validate();
        if !errors.is_empty() {
            return Err(ConfigError::Validation(errors));
        }
        let previous = self.live.current();
        let diff = diff(&previous, &candidate);
        self.live.replace(candidate);
        Ok(diff)
    }

    /// Watch the file until the cancellation token fires.
    pub async fn run(&self, cancellation: tokio_util::sync::CancellationToken) {
        let mut last_seen = self.modified_at();
        let mut ticker = tokio::time::interval(self.interval);
        loop {
            tokio::select! {
                _ = cancellation.cancelled() => break,
                _ = ticker.tick() => {
                    let current = self.modified_at();
                    if current == last_seen {
                        continue;
                    }
                    last_seen = current;
                    match self.reload_once().await {
                        Ok(diff) if diff.is_empty() => {}
                        Ok(diff) => {
                            tracing::info!(changed = ?diff.changed, "the configuration was reloaded");
                        }
                        Err(error) => {
                            // The previous configuration stays in force. A broken edit must
                            // not take the agent down with it.
                            tracing::warn!(error = %error, "the configuration was not reloaded; the previous one stays in force");
                        }
                    }
                }
            }
        }
    }

    /// The file's modification time, as a comparable value.
    fn modified_at(&self) -> Option<std::time::SystemTime> {
        std::fs::metadata(&self.path)
            .and_then(|metadata| metadata.modified())
            .ok()
    }
}

/// The sections that differ between two configurations.
///
/// The comparison is on the serialized form, so a section that did not change is not
/// reported, and one that did is reported by name.
pub fn diff(previous: &Config, candidate: &Config) -> ConfigDiff {
    let mut changed = Vec::new();
    let before = serde_json::to_string(previous).unwrap_or_default();
    let after = serde_json::to_string(candidate).unwrap_or_default();
    if before == after {
        return ConfigDiff::default();
    }
    // The serialized form is a JSON object; the top-level keys are the sections.
    if let (Ok(before), Ok(after)) = (
        serde_json::from_str::<serde_json::Value>(&before),
        serde_json::from_str::<serde_json::Value>(&after),
    ) {
        let (Some(before), Some(after)) = (before.as_object(), after.as_object()) else {
            return ConfigDiff {
                changed: vec!["<document>".to_string()],
            };
        };
        let mut names: Vec<&String> = before.keys().chain(after.keys()).collect();
        names.sort();
        names.dedup();
        for name in names {
            if before.get(name) != after.get(name) {
                changed.push(name.clone());
            }
        }
    }
    ConfigDiff { changed }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unchanged_configuration_has_no_diff() {
        let config = Config::default();
        let diff = diff(&config, &config.clone());
        assert!(diff.is_empty());
    }

    #[test]
    fn a_changed_section_is_named() {
        let previous = Config::default();
        let mut candidate = previous.clone();
        candidate.agent.max_steps = 99;
        let diff = diff(&previous, &candidate);
        assert!(!diff.is_empty());
        assert!(diff.changed.contains(&"agent".to_string()));
    }

    #[tokio::test]
    async fn a_live_configuration_is_replaced() {
        let live = LiveConfig::new(Config::default());
        let mut candidate = live.current();
        candidate.agent.max_steps = 42;
        live.replace(candidate);
        assert_eq!(live.current().agent.max_steps, 42);
    }
}
