use serde::{Deserialize, Serialize};

use crate::advanced::SubagentMode;
use crate::error::{SubagentError, SubagentResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SubagentsConfig {
    pub enabled: bool,
    pub max_concurrent_children: usize,
    pub default_max_steps: u64,
    pub default_timeout_secs: u64,
    pub default_strategy: String,
    pub verify_results: bool,
    pub event_buffer: usize,
    pub max_lineage_depth: u32,
    pub default_owner: String,
    pub close_drain_secs: u64,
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
        let config = SubagentsConfig {
            max_concurrent_children: 0,
            ..SubagentsConfig::default()
        };
        assert!(config.validate().is_err());

        let config = SubagentsConfig {
            default_strategy: "  ".into(),
            ..SubagentsConfig::default()
        };
        assert!(config.validate().is_err());

        let config = SubagentsConfig {
            default_owner: String::new(),
            ..SubagentsConfig::default()
        };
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
