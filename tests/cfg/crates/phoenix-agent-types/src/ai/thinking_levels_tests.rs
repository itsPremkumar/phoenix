// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\ai\thinking_levels.rs
// original inline module name: tests

    use super::*;
    use crate::ai::{ModelCost, ModelInput, ThinkingLevelMap};
    use crate::JsNumber;

    fn model(reasoning: bool, map: Option<ThinkingLevelMap>) -> Model {
        Model {
            id: "m".into(),
            name: "m".into(),
            api: "openai-completions".into(),
            provider: "test".into(),
            base_url: "http://localhost".into(),
            reasoning,
            thinking_level_map: map,
            input: vec![ModelInput::Text],
            cost: ModelCost {
                input: JsNumber::from(0.0),
                output: JsNumber::from(0.0),
                cache_read: JsNumber::from(0.0),
                cache_write: JsNumber::from(0.0),
            },
            context_window: 128_000,
            max_tokens: 8_192,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        }
