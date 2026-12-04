use serde::{Deserialize, Serialize};

use crate::error::{EvolutionError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Skill,
    Prompt,
    ToolDescription,
}

impl TargetKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            TargetKind::Skill => "skill",
            TargetKind::Prompt => "prompt",
            TargetKind::ToolDescription => "tool_description",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "skill" => Some(TargetKind::Skill),
            "prompt" => Some(TargetKind::Prompt),
            "tool_description" => Some(TargetKind::ToolDescription),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvolutionTarget {
    pub kind: TargetKind,
    pub name: String,
}

impl EvolutionTarget {
    pub fn new(kind: TargetKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
        }
    }

    pub fn key(&self) -> String {
        format!("{}:{}", self.kind.as_str(), self.name)
    }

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvolutionConfig {
    pub iterations: usize,
    pub population_size: usize,
    pub optimizer_model: String,
    pub eval_model: String,
    pub judge_model: String,

    pub max_skill_size: usize,
    pub max_tool_desc_size: usize,
    pub max_param_desc_size: usize,
    pub max_growth: f64,

    pub eval_dataset_size: usize,
    pub train_ratio: f64,
    pub val_ratio: f64,
    pub holdout_ratio: f64,

    pub min_improvement: f64,
    pub max_regression: f64,
    pub confidence_threshold: f64,

    pub iteration_timeout_secs: u64,
    pub run_timeout_secs: u64,
    pub max_retries: u32,
    pub max_concurrent_jobs: usize,
    pub max_tokens: Option<i64>,
    pub max_cost_micros: Option<i64>,

    pub require_approval: bool,
    pub allow_session_history: bool,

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
        // `default-chat` is a session/thread naming token, not a model id. It
        // was shipped as eval_model and failed on the first model call; refuse
        // it here so the misconfiguration is reported at load/run start.
        for (role, model) in [
            ("optimizer", &self.optimizer_model),
            ("eval", &self.eval_model),
            ("judge", &self.judge_model),
        ] {
            if model.trim() == "default-chat" {
                return Err(EvolutionError::Config(format!(
                    "evolution.{role}_model is `default-chat`, which is not a configured model id"
                )));
            }
            if model.chars().any(char::is_whitespace) {
                return Err(EvolutionError::Config(format!(
                    "evolution.{role}_model must be a single model id"
                )));
            }
        }
        Ok(())
    }

    /// Validate every resolved model id against the configured model catalog.
    /// Callers should invoke this at config load and again at run start so an
    /// unconfigured id fails before any model call is attempted.
    pub fn validate_model_ids(&self, configured: &[String]) -> Result<()> {
        for (role, model) in [
            ("optimizer", self.optimizer_model()),
            ("eval", &self.eval_model),
            ("judge", self.judge_model()),
        ] {
            if model.trim().is_empty() {
                return Err(EvolutionError::Config(format!(
                    "evolution.{role}_model is not configured"
                )));
            }
            if !configured.iter().any(|id| id.as_str() == model) {
                return Err(EvolutionError::Config(format!(
                    "evolution.{role}_model `{model}` is not in the configured model catalog"
                )));
            }
        }
        Ok(())
    }

    pub fn optimizer_model(&self) -> &str {
        if self.optimizer_model.is_empty() {
            &self.eval_model
        } else {
            &self.optimizer_model
        }
    }

    pub fn judge_model(&self) -> &str {
        if self.judge_model.is_empty() {
            &self.eval_model
        } else {
            &self.judge_model
        }
    }
}

impl From<&phoenix_config::EvolutionSettings> for EvolutionConfig {
    fn from(settings: &phoenix_config::EvolutionSettings) -> Self {
        // Old Phoenix profiles used `default-chat` as a placeholder here.
        // It is a conversation id, not a model catalog id. Empty role models
        // intentionally inherit the active model policy at the host boundary.
        let configured_model = |model: &str| {
            if model.trim() == "default-chat" {
                String::new()
            } else {
                model.to_owned()
            }
        };
        Self {
            iterations: settings.iterations,
            population_size: settings.population_size,
            optimizer_model: configured_model(&settings.optimizer_model),
            eval_model: configured_model(&settings.eval_model),
            judge_model: configured_model(&settings.judge_model),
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
    fn an_unconfigured_placeholder_model_is_refused_at_validation() {
        let config = EvolutionConfig {
            eval_model: "default-chat".into(),
            ..Default::default()
        };
        let error = config.validate().unwrap_err().to_string();
        assert!(error.contains("default-chat"), "{error}");
    }

    #[test]
    fn every_resolved_model_id_must_exist_in_the_catalog() {
        let config = EvolutionConfig {
            eval_model: "eval-model".into(),
            ..Default::default()
        };
        let catalog = ["eval-model".to_string()];
        config.validate_model_ids(&catalog).unwrap();
        assert!(config.validate_model_ids(&[]).is_err());
        let missing = EvolutionConfig {
            eval_model: "not-configured".into(),
            ..Default::default()
        };
        assert!(missing.validate_model_ids(&catalog).is_err());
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
