const WIRE_EFFORTS: [&str; 3] = ["low", "high", "max"];

const DEFAULT_EFFORT: &str = "high";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeepSeekThinking {
    pub enabled: bool,
    pub effort: Option<&'static str>,
}

fn is_deepseek_host(base_url: &str) -> bool {
    base_url.to_ascii_lowercase().contains("deepseek")
}

fn is_deepseek_model(model: &str) -> bool {
    super::qwen::bare_model_id(model).starts_with("deepseek")
}

pub(crate) fn serves_deepseek(base_url: &str, model: &str) -> bool {
    (is_deepseek_model(model) || is_deepseek_host(base_url))
        && !super::factory::is_local_base_url(base_url)
}

pub(crate) fn resolve(
    configured_effort: Option<&str>,
    configured_enable_thinking: Option<bool>,
) -> DeepSeekThinking {
    let effort = configured_effort.map(str::trim).unwrap_or_default();
    let lowered = effort.to_ascii_lowercase();

    let disabled_by_effort = matches!(lowered.as_str(), "off" | "none" | "disabled");
    if configured_enable_thinking == Some(false) || disabled_by_effort {
        return DeepSeekThinking {
            enabled: false,
            effort: None,
        };
    }

    let effort = WIRE_EFFORTS
        .iter()
        .find(|rung| **rung == lowered)
        .copied()
        .unwrap_or(DEFAULT_EFFORT);

    DeepSeekThinking {
        enabled: true,
        effort: Some(effort),
    }
}

pub(crate) const DEFAULT_CONTEXT_WINDOW: u32 = 1_000_000;

pub(crate) fn default_context_window(model: &str) -> Option<u32> {
    is_deepseek_model(model).then_some(DEFAULT_CONTEXT_WINDOW)
}
