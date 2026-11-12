//! The model a bot runs on.
//!
//! The rule for which model a bot gets was written down in three places and
//! implemented in three places, which is how a bot ended up on one model in
//! one panel and another model in another. This module is the rule, once.

/// The order a bot's model is decided in.
///
/// The first source that has an answer wins.
pub(crate) const MODEL_PRECEDENCE: &[&str] = &[
    "request",
    "bot.model_config",
    "bot.model",
    "custom_agent",
    "default",
];

/// The model a bot runs on, and where that answer came from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedBotModel {
    /// The model to run on. `None` means the host's own default.
    pub model: Option<String>,
    /// Which source in [`MODEL_PRECEDENCE`] answered.
    pub source: String,
    /// The order the sources are consulted in, so the answer can be read.
    pub precedence: &'static [&'static str],
    /// The sampling temperature, when the profile sets one.
    pub temperature: Option<f32>,
    /// The output token ceiling, when the profile sets one.
    pub max_output_tokens: Option<u32>,
    /// The reasoning effort, when the profile sets one.
    pub reasoning_effort: Option<String>,
    /// Whether thinking is on, when the profile says.
    pub thinking_enabled: Option<bool>,
}

impl ResolvedBotModel {
    /// The model a bot runs on, given every source that could answer.
    ///
    /// * `request` — the caller asked for a model for this run.
    /// * `bot_model_config` — the operator's own configuration for the bot.
    /// * `bot_model` — the model named on the profile.
    /// * `custom_agent` — the model in the profile's custom-agent metadata.
    /// * `default` — nothing said, so the host's default is used.
    pub fn resolve(
        request: Option<&str>,
        bot_model_config: Option<&str>,
        bot_model: Option<&str>,
        custom_agent: Option<&str>,
    ) -> Self {
        let pick = |value: Option<&str>| -> Option<String> {
            value
                .map(str::trim)
                .filter(|value| !value.is_empty() && *value != "inherit")
                .map(str::to_string)
        };
        let candidates = [
            ("request", request),
            ("bot.model_config", bot_model_config),
            ("bot.model", bot_model),
            ("custom_agent", custom_agent),
        ];
        // The order of the candidates is the rule; the list says it out loud,
        // so a reader does not have to count the arguments to know it.
        debug_assert_eq!(
            candidates
                .iter()
                .map(|(source, _)| *source)
                .collect::<Vec<_>>(),
            MODEL_PRECEDENCE[..candidates.len()].to_vec()
        );
        let (model, source) = candidates
            .into_iter()
            .find_map(|(source, value)| pick(value).map(|value| (value, source)))
            .map(|(value, source)| (Some(value), source.to_string()))
            .unwrap_or_else(|| (None, "default".to_string()));
        Self {
            model,
            source,
            precedence: MODEL_PRECEDENCE,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_wins_over_everything() {
        let resolved = ResolvedBotModel::resolve(
            Some("asked"),
            Some("configured"),
            Some("profiled"),
            Some("custom"),
        );
        assert_eq!(resolved.model.as_deref(), Some("asked"));
        assert_eq!(resolved.source, "request");
    }

    #[test]
    fn the_precedence_is_the_documented_one() {
        assert_eq!(
            ResolvedBotModel::resolve(None, Some("configured"), Some("profiled"), None).source,
            "bot.model_config"
        );
        assert_eq!(
            ResolvedBotModel::resolve(None, None, Some("profiled"), None).source,
            "bot.model"
        );
        assert_eq!(
            ResolvedBotModel::resolve(None, None, None, Some("custom")).source,
            "custom_agent"
        );
        assert_eq!(ResolvedBotModel::resolve(None, None, None, None).source, "default");
    }

    #[test]
    fn inherit_and_empty_are_not_answers() {
        let resolved = ResolvedBotModel::resolve(None, None, Some("inherit"), None);
        assert_eq!(resolved.source, "default");
        assert_eq!(resolved.model, None);
    }
}
