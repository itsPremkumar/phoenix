#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QwenFamily {
    TieredEffort,
    HybridThinking,
}

const TIERED_EFFORT_PREFIX: &str = "qwen3.8-max";

const EFFORT_DISABLED: &str = "none";

const DEFAULT_TIERED_EFFORT: &str = "xhigh";

pub(crate) fn family(model: &str) -> Option<QwenFamily> {
    let m = super::qwen::bare_model_id(model);
    if m.starts_with(TIERED_EFFORT_PREFIX) {
        Some(QwenFamily::TieredEffort)
    } else if m.starts_with("qwen") {
        Some(QwenFamily::HybridThinking)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct QwenThinkingKnobs {
    pub(crate) reasoning_effort: Option<String>,
    pub(crate) enable_thinking: Option<bool>,
}

pub(crate) fn resolve(
    model: &str,
    configured_effort: Option<&str>,
    configured_enable_thinking: Option<bool>,
) -> QwenThinkingKnobs {
    match family(model) {
        None => QwenThinkingKnobs::default(),
        Some(QwenFamily::TieredEffort) => {
            if configured_enable_thinking == Some(false) {
                return QwenThinkingKnobs {
                    reasoning_effort: Some(EFFORT_DISABLED.to_string()),
                    enable_thinking: None,
                };
            }
            QwenThinkingKnobs {
                reasoning_effort: Some(
                    configured_effort
                        .unwrap_or(DEFAULT_TIERED_EFFORT)
                        .to_string(),
                ),
                enable_thinking: None,
            }
        }
        Some(QwenFamily::HybridThinking) => QwenThinkingKnobs {
            reasoning_effort: configured_effort.map(str::to_string),
            enable_thinking: Some(configured_enable_thinking.unwrap_or(true)),
        },
    }
}

pub(crate) fn preserve_thinking_for(base_url: &str, model: &str) -> bool {
    super::qwen::serves_qwen_remotely(base_url, model)
}
