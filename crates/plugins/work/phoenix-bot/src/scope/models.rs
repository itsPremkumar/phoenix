pub(crate) const MODEL_PRECEDENCE: &[&str] = &[
    "request",
    "bot.model_config",
    "bot.model",
    "custom_agent",
    "default",
];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedBotModel {
    pub model: Option<String>,
    pub source: String,
    pub precedence: &'static [&'static str],
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub thinking_enabled: Option<bool>,
}

impl ResolvedBotModel {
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
        assert_eq!(
            ResolvedBotModel::resolve(None, None, None, None).source,
            "default"
        );
    }

    #[test]
    fn inherit_and_empty_are_not_answers() {
        let resolved = ResolvedBotModel::resolve(None, None, Some("inherit"), None);
        assert_eq!(resolved.source, "default");
        assert_eq!(resolved.model, None);
    }
}
