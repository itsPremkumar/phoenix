//! Configuration for an evolution run.
//!
//! The shape follows the reference implementation's `EvolutionConfig`, with the Hermes-specific
//! paths replaced by Phoenix's own configuration and the hard-coded model names replaced by
//! Phoenix model ids.

use serde::{Deserialize, Serialize};

use crate::error::{EvolutionError, Result};

/// What an evolution run optimises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    /// A `SKILL.md` skill.
    Skill,
    /// A section of the system prompt.
    Prompt,
    /// A tool's description and usage instructions.
    ToolDescription,
}

impl TargetKind {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            TargetKind::Skill => "skill",
            TargetKind::Prompt => "prompt",
            TargetKind::ToolDescription => "tool_description",
        }
    }

    /// Parse a target kind.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "skill" => Some(TargetKind::Skill),
            "prompt" => Some(TargetKind::Prompt),
            "tool_description" => Some(TargetKind::ToolDescription),
            _ => None,
        }
    }
}

/// A target an evolution run optimises.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionTarget {
    /// The kind of artifact.
    pub kind: TargetKind,
    /// The artifact's name, such as a skill name.
    pub name: String,
}

impl EvolutionTarget {
    /// Build a target.
    pub fn new(kind: TargetKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
        }
    }

    /// The key used to serialise the target, such as `skill:release`.
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind.as_str(), self.name)
    }

    /// Parse a target key.
    pub fn from_key(key: &str) -> Result<Self> {
        let (kind, name) = key
            .split_once(':')
            .ok_or_else(|| EvolutionError::Config(format!("`{key}` is not a target key")))?;
        let kind = TargetKind::parse(kind)
            .ok_or_else(|| EvolutionError::Config(format!("unknown target kind `{kind}`")))?;
        Ok(Self {
            kind,
            name: name.to_string(),
        })
    }
}

/// The constraints and budgets an evolution run operates under.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvolutionConfig {
    /// How many optimization iterations to run.
    pub iterations: usize,
    /// How many candidates to generate per iteration.
    pub population_size: usize,
    /// The Phoenix model id used for candidate generation and reflection.
    pub optimizer_model: String,
    /// The Phoenix model id used for evaluation.
    pub eval_model: String,
    /// The Phoenix model id used for dataset generation.
    pub judge_model: String,

    /// The largest a skill file may be, in bytes.
    pub max_skill_size: usize,
    /// The largest a tool description may be, in characters.
    pub max_tool_desc_size: usize,
    /// The largest a parameter description may be, in characters.
    pub max_param_desc_size: usize,
    /// The largest relative growth a candidate may show against the baseline, as a fraction.
    pub max_growth: f64,

    /// How many examples the evaluation dataset holds.
    pub eval_dataset_size: usize,
    /// The fraction of examples used for training.
    pub train_ratio: f64,
    /// The fraction used for validation.
    pub val_ratio: f64,
    /// The fraction held out for the final comparison.
    pub holdout_ratio: f64,

    /// The minimum improvement a candidate must show to be considered an improvement.
    ///
    /// A candidate that merely ties the baseline is not an improvement.
    pub min_improvement: f64,
    /// The largest regression the gate tolerates, as a fraction of the baseline.
    pub max_regression: f64,
    /// The number of standard deviations below which a score difference is treated as noise.
    pub confidence_threshold: f64,

    /// The wall-clock budget for one iteration, in seconds.
    pub iteration_timeout_secs: u64,
    /// The wall-clock budget for the whole run, in seconds.
    pub run_timeout_secs: u64,
    /// How many times a failed provider call is retried.
    pub max_retries: u32,
    /// How many evolution jobs may run at once.
    pub max_concurrent_jobs: usize,
    /// The token budget for one run.
    pub max_tokens: Option<i64>,
    /// The spending budget for one run, in micro-units.
    pub max_cost_micros: Option<i64>,

    /// Whether a promoted candidate needs an explicit approval.
    ///
    /// On by default. It may only be turned off for narrowly scoped, low-risk targets, and the
    /// promotion gate still refuses candidates that violate a policy.
    pub require_approval: bool,
    /// Whether the run may read historical session traces as evaluation examples.
    ///
    /// Off by default: private conversation history must not be used for optimization without
    /// an explicit authorization.
    pub allow_session_history: bool,

    /// The bundle the run starts from, when it does not start from the live target.
    ///
    /// A run normally starts from the target's current body. Naming a bundle starts it
    /// from that exact content instead, so a run can be repeated against a known
    /// starting point.
    #[serde(default)]
    pub base_bundle_id: Option<String>,
}

impl Default for EvolutionConfig {
    fn default() -> Self {
        Self {
            iterations: 10,
            population_size: 5,
            optimizer_model: String::new(),
            eval_model: String::new(),
            judge_model: String::new(),
            max_skill_size: 15_000,
            max_tool_desc_size: 500,
            max_param_desc_size: 200,
            max_growth: 0.2,
            eval_dataset_size: 20,
            train_ratio: 0.5,
            val_ratio: 0.25,
            holdout_ratio: 0.25,
            min_improvement: 0.0,
            max_regression: 0.02,
            confidence_threshold: 0.0,
            iteration_timeout_secs: 300,
            run_timeout_secs: 3_600,
            max_retries: 2,
            max_concurrent_jobs: 1,
            max_tokens: None,
            max_cost_micros: None,
            require_approval: true,
            allow_session_history: false,
            base_bundle_id: None,
        }
    }
}

impl EvolutionConfig {
    /// Validate the configuration.
    ///
    /// The checks are deliberately strict: an evolution run that cannot be bounded is not
    /// started.
    pub fn validate(&self) -> Result<()> {
        if self.iterations == 0 {
            return Err(EvolutionError::Config(
                "iterations must be at least one".into(),
            ));
        }
        if self.iterations > 1_000 {
            return Err(EvolutionError::Config(
                "iterations must not exceed 1000".into(),
            ));
        }
        if self.population_size == 0 {
            return Err(EvolutionError::Config(
                "population_size must be at least one".into(),
            ));
        }
        if self.population_size > 64 {
            return Err(EvolutionError::Config(
                "population_size must not exceed 64".into(),
            ));
        }
        let ratio_sum = self.train_ratio + self.val_ratio + self.holdout_ratio;
        if (ratio_sum - 1.0).abs() > 0.01 {
            return Err(EvolutionError::Config(
                "the train, val and holdout ratios must sum to 1".into(),
            ));
        }
        if self.max_skill_size == 0 || self.max_tool_desc_size == 0 {
            return Err(EvolutionError::Config(
                "the size limits must be greater than zero".into(),
            ));
        }
        if !(0.0..=1.0).contains(&self.max_growth) {
            return Err(EvolutionError::Config(
                "max_growth must be between 0 and 1".into(),
            ));
        }
        if self.max_concurrent_jobs == 0 {
            return Err(EvolutionError::Config(
                "max_concurrent_jobs must be at least one".into(),
            ));
        }
        Ok(())
    }

    /// The model used for candidate generation, falling back to the evaluation model.
    pub fn optimizer_model(&self) -> &str {
        if self.optimizer_model.is_empty() {
            &self.eval_model
        } else {
            &self.optimizer_model
        }
    }

    /// The model used for dataset generation, falling back to the evaluation model.
    pub fn judge_model(&self) -> &str {
        if self.judge_model.is_empty() {
            &self.eval_model
        } else {
            &self.judge_model
        }
    }
}

/// Convert Phoenix's operator-facing settings into the engine's configuration.
///
/// The two shapes are kept separate on purpose: `phoenix-config` is the file the operator
/// edits, and `EvolutionConfig` is the validated configuration the engine runs under.
impl From<&phoenix_config::EvolutionSettings> for EvolutionConfig {
    fn from(settings: &phoenix_config::EvolutionSettings) -> Self {
        Self {
            iterations: settings.iterations,
            population_size: settings.population_size,
            optimizer_model: settings.optimizer_model.clone(),
            eval_model: settings.eval_model.clone(),
            judge_model: settings.judge_model.clone(),
            max_skill_size: settings.max_skill_size,
            max_tool_desc_size: settings.max_tool_desc_size,
            max_param_desc_size: 200,
            max_growth: settings.max_growth,
            eval_dataset_size: settings.eval_dataset_size,
            train_ratio: settings.train_ratio,
            val_ratio: settings.val_ratio,
            holdout_ratio: settings.holdout_ratio,
            min_improvement: settings.min_improvement,
            max_regression: settings.max_regression,
            confidence_threshold: settings.confidence_threshold,
            iteration_timeout_secs: settings.iteration_timeout_secs,
            run_timeout_secs: settings.run_timeout_secs,
            max_retries: settings.max_retries,
            max_concurrent_jobs: settings.max_concurrent_jobs,
            max_tokens: settings.max_tokens,
            max_cost_micros: settings.max_cost_micros,
            require_approval: settings.require_approval,
            allow_session_history: settings.allow_session_history,
            // The operator's file does not name a bundle; the run starts from the live
            // target unless the caller names one itself.
            base_bundle_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_configuration_is_valid() {
        assert!(EvolutionConfig::default().validate().is_ok());
    }

    #[test]
    fn zero_iterations_are_refused() {
        let config = EvolutionConfig {
            iterations: 0,
            ..Default::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn ratios_must_sum_to_one() {
        let config = EvolutionConfig {
            train_ratio: 0.5,
            val_ratio: 0.5,
            holdout_ratio: 0.5,
            ..Default::default()
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn targets_round_trip_through_their_key() {
        let target = EvolutionTarget::new(TargetKind::Skill, "release");
        assert_eq!(target.key(), "skill:release");
        assert_eq!(EvolutionTarget::from_key("skill:release").unwrap(), target);
    }

    #[test]
    fn an_unknown_target_kind_is_refused() {
        assert!(EvolutionTarget::from_key("widget:release").is_err());
        assert!(EvolutionTarget::from_key("release").is_err());
    }

    #[test]
    fn the_optimizer_model_falls_back_to_the_evaluation_model() {
        let config = EvolutionConfig {
            eval_model: "eval".into(),
            ..Default::default()
        };
        assert_eq!(config.optimizer_model(), "eval");
        assert_eq!(config.judge_model(), "eval");
    }

    #[test]
    fn the_operators_settings_convert_into_the_engine_configuration() {
        let settings = phoenix_config::EvolutionSettings {
            iterations: 3,
            population_size: 2,
            eval_model: "eval-model".into(),
            require_approval: false,
            ..Default::default()
        };
        let config = EvolutionConfig::from(&settings);
        assert_eq!(config.iterations, 3);
        assert_eq!(config.population_size, 2);
        assert_eq!(config.eval_model, "eval-model");
        assert!(!config.require_approval);
        assert!(config.validate().is_ok());
    }
}
