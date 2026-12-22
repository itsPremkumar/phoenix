use serde_json::{json, Map, Value};

use crate::providers::anthropic::convert::{convert_messages, convert_tools};
use crate::providers::anthropic::{
    get_anthropic_compat, is_always_on_adaptive_thinking_model, supports_adaptive_thinking,
    AnthropicOptions, AnthropicThinkingDisplay, CacheControl,
};
use crate::types::{Context, Model, StreamOptions};
use crate::utils_inner::sanitize_unicode::sanitize_surrogates;

#[allow(clippy::too_many_lines)]
pub(crate) fn build_params(
    model: &Model,
    context: &Context,
    is_oauth_token: bool,
    options: Option<&AnthropicOptions>,
    cache_control: Option<&CacheControl>,
) -> Value {
    let base = options.map_or_else(StreamOptions::default, |options| options.base.clone());
    let mut params = Map::new();
    params.insert("model".into(), json!(model.id));
    params.insert(
        "messages".into(),
        json!(convert_messages(
            context,
            model,
            is_oauth_token,
            cache_control
        )),
    );
    params.insert(
        "max_tokens".into(),
        json!(base.max_tokens.unwrap_or(model.max_tokens.saturating_div(3))),
    );
    params.insert("stream".into(), json!(true));

    attach_system_prompt(&mut params, context, is_oauth_token, cache_control);

    if let Some(temperature) = base.temperature {
        if options.map(|options| options.thinking_enabled) != Some(Some(true))
            && !is_always_on_adaptive_thinking_model(&model.id)
        {
            params.insert("temperature".into(), json!(temperature));
        }
    }

    if let Some(tools) = &context.tools {
        if !tools.is_empty() {
            params.insert(
                "tools".into(),
                json!(convert_tools(
                    tools,
                    is_oauth_token,
                    get_anthropic_compat(model).supports_eager_tool_input_streaming,
                    cache_control,
                )),
            );
        }
    }

    if model.reasoning {
        match options.map(|options| options.thinking_enabled) {
            Some(Some(true)) => {
                let display = options
                    .and_then(|options| options.thinking_display)
                    .unwrap_or(AnthropicThinkingDisplay::Summarized);
                if supports_adaptive_thinking(&model.id) {
                    params.insert(
                        "thinking".into(),
                        json!({ "type": "adaptive", "display": display.as_str() }),
                    );
                    if let Some(effort) = options.and_then(|options| options.effort) {
                        params.insert(
                            "output_config".into(),
                            json!({ "effort": effort.as_str() }),
                        );
                    }
                } else {
                    params.insert(
                        "thinking".into(),
                        json!({
                            "type": "enabled",
                            "budget_tokens": options.and_then(|options| options.thinking_budget_tokens).unwrap_or(1024),
                            "display": display.as_str(),
                        }),
                    );
                }
            }
            Some(Some(false)) if !is_always_on_adaptive_thinking_model(&model.id) => {
                params.insert("thinking".into(), json!({ "type": "disabled" }));
            }
            _ => {}
        }
    }

    if let Some(metadata) = &base.metadata {
        if let Some(user_id) = metadata.get("user_id").and_then(|value| value.as_str()) {
            params.insert("metadata".into(), json!({ "user_id": user_id }));
        }
    }

    if let Some(tool_choice) = options.and_then(|options| options.tool_choice.as_ref()) {
        params.insert("tool_choice".into(), tool_choice.to_json());
    }

    Value::Object(params)
}

fn attach_system_prompt(
    params: &mut Map<String, Value>,
    context: &Context,
    is_oauth_token: bool,
    cache_control: Option<&CacheControl>,
) {
    if is_oauth_token {
        let mut system = vec![json!({
            "type": "text",
            "text": "You are Claude Code, Anthropic's official CLI for Claude.",
        })];
        if let Some(cache_control) = cache_control {
            if let Some(first) = system.first_mut().and_then(Value::as_object_mut) {
                first.insert("cache_control".into(), cache_control.to_json());
            }
        }
        if let Some(system_prompt) = &context.system_prompt {
            let mut entry = json!({
                "type": "text",
                "text": sanitize_surrogates(system_prompt),
            });
            if let Some(cache_control) = cache_control {
                if let Some(object) = entry.as_object_mut() {
                    object.insert("cache_control".into(), cache_control.to_json());
                }
            }
            system.push(entry);
        }
        params.insert("system".into(), json!(system));
        return;
    }
    let Some(system_prompt) = &context.system_prompt else {
        return;
    };
    let mut entry = json!({
        "type": "text",
        "text": sanitize_surrogates(system_prompt),
    });
    if let Some(cache_control) = cache_control {
        if let Some(object) = entry.as_object_mut() {
            object.insert("cache_control".into(), cache_control.to_json());
        }
    }
    params.insert("system".into(), json!([entry]));
}

#[cfg(test)]
mod tests {
    use super::build_params;
    use crate::providers::anthropic::{AnthropicEffort, AnthropicOptions};
    use crate::types::{
        zero_model_cost, Context, Message, Model, ModelInput, UserMessage, UserMessageContent,
    };
    use serde_json::{json, Map};

    fn thinking_params(model_id: &str) -> (serde_json::Value, serde_json::Value) {
        let model = Model {
            id: model_id.into(),
            name: model_id.into(),
            api: "anthropic-messages".into(),
            provider: "anthropic".into(),
            base_url: "https://api.anthropic.com".into(),
            reasoning: true,
            thinking_level_map: None,
            input: vec![ModelInput::Text],
            cost: zero_model_cost(),
            context_window: 200_000,
            max_tokens: 64_000,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        };
        let context = Context {
            system_prompt: None,
            messages: vec![Message::User(UserMessage {
                content: UserMessageContent::Text("Hi".into()),
                timestamp: 1,
                rest: Map::default(),
            })],
            tools: None,
        };
        let options = AnthropicOptions {
            thinking_enabled: Some(true),
            thinking_budget_tokens: Some(2048),
            effort: Some(AnthropicEffort::Medium),
            ..Default::default()
        };
        let params = build_params(&model, &context, false, Some(&options), None);
        (params["thinking"].clone(), params["output_config"].clone())
    }

    #[test]
    fn haiku_5_requests_adaptive_thinking() {
        for model_id in ["claude-haiku-5-5", "claude-haiku-5.5"] {
            assert_eq!(
                thinking_params(model_id),
                (
                    json!({ "type": "adaptive", "display": "summarized" }),
                    json!({ "effort": "medium" }),
                ),
                "{model_id}"
            );
        }
    }

    #[test]
    fn haiku_4_5_keeps_budget_thinking() {
        assert_eq!(
            thinking_params("claude-haiku-4-5"),
            (
                json!({ "type": "enabled", "budget_tokens": 2048, "display": "summarized" }),
                serde_json::Value::Null,
            )
        );
    }
}
