//! The subagents configuration block: `[subagents]`.
//!
//! Every knob the runtime reads comes from here, with defaults that match the
//! delegation core's (`max_iterations` 250 → here 150 steps for the research
//! preset; the 24,000-character summary ceiling → here the same default). The
//! config validates before the runtime is constructed, so a bad value is a
//! startup error, not a mid-run surprise.

use serde::{Deserialize, Serialize};

use crate::advanced::SubagentMode;
use crate::error::{SubagentError, SubagentResult};

/// The `[subagents]` settings block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SubagentsConfig {
    /// Whether the subagent platform is available at all. `false` keeps the
    /// plugin out of the composition: the tools disappear, nothing errors.
    pub enabled: bool,
    /// How many children may execute at once across the whole runtime. The
    /// concurrency limiter is enforced by the host, not by the model.
    pub max_concurrent_children: usize,
    /// The step ceiling a child inherits when neither its preset nor its request
    /// names one.
    pub default_max_steps: u64,
    /// The wall-clock ceiling in seconds a child inherits when nothing narrower
    /// is set. Zero disables the timeout.
    pub default_timeout_secs: u64,
    /// The strategy children run through when their request names none.
    pub default_strategy: String,
    /// Whether finished results pass through the verifier chain before they
    /// promote to `completed`.
    pub verify_results: bool,
    /// How many journal entries the in-memory sink keeps per run.
    pub event_buffer: usize,
    /// How deep child lineages may grow from a root run.
    pub max_lineage_depth: u32,
    /// The owner scope children run in when their request names none.
    pub default_owner: String,
    /// The wall-clock ceiling applied while closing: how long `close(drain)`
    /// waits for live children before cancelling them.
    pub close_drain_secs: u64,
    /// The advanced feature modes an operator opts into. Empty (the default)
    /// keeps only the built-in workflow patterns; `all` enables the whole
    /// advanced arena. Each mode adds its workflow pattern to the live registry
    /// only for runtimes built from this config.
    #[serde(default)]
    pub advanced_modes: Vec<SubagentMode>,
}

impl Default for SubagentsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_concurrent_children: 8,
            default_max_steps: 150,
            default_timeout_secs: 1800,
            default_strategy: "delegate".into(),
            verify_results: false,
            event_buffer: 4096,
            max_lineage_depth: 3,
            default_owner: "default".into(),
            close_drain_secs: 30,
            advanced_modes: Vec::new(),
        }
    }
}

impl SubagentsConfig {
    /// Validate before anything activates: counts are non-zero where they must
    /// be, names are clean, and the budget axes are sane.
    pub fn validate(&self) -> SubagentResult<()> {
        if self.max_concurrent_children == 0 {
            return Err(SubagentError::InvalidRequest(
                "subagents.max_concurrent_children must be at least 1".into(),
            ));
        }
        if self.default_strategy.trim().is_empty() {
            return Err(SubagentError::InvalidRequest(
                "subagents.default_strategy must name a strategy".into(),
            ));
        }
        if self.default_owner.trim().is_empty() {
            return Err(SubagentError::InvalidRequest(
                "subagents.default_owner must name an owner scope".into(),
            ));
        }
        if self.event_buffer == 0 {
            return Err(SubagentError::InvalidRequest(
                "subagents.event_buffer must be at least 1".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_valid() {
        assert!(SubagentsConfig::default().validate().is_ok());
        let config = SubagentsConfig::default();
        assert!(config.enabled);
        assert_eq!(config.max_concurrent_children, 8);
        assert_eq!(config.default_strategy, "delegate");
        assert_eq!(config.max_lineage_depth, 3);
    }

    #[test]
    fn broken_values_are_named_refusals() {
        let mut config = SubagentsConfig::default();
        config.max_concurrent_children = 0;
        assert!(config.validate().is_err());

        let mut config = SubagentsConfig::default();
        config.default_strategy = "  ".into();
        assert!(config.validate().is_err());

        let mut config = SubagentsConfig::default();
        config.default_owner = String::new();
        assert!(config.validate().is_err());
    }

    #[test]
    fn partial_settings_keep_the_defaults() {
        let parsed: SubagentsConfig = serde_json::from_str(
            &serde_json::to_string(&serde_json::json!({
                "max_concurrent_children": 4,
                "verify_results": true
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            parsed,
            SubagentsConfig {
                max_concurrent_children: 4,
                verify_results: true,
                ..SubagentsConfig::default()
            }
        );
        assert!(parsed.validate().is_ok());
    }
}
