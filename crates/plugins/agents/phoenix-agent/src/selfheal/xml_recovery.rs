use phoenix_core::ToolCall;
use serde_json::Value;

use super::{SelfHealAction, SelfHealContext, SelfHealDetector};

const TAGS: &[&str] = &[
    "tool_call",
    "tool_use",
    "function_call",
    "function_calls",
    "invoke",
];

#[derive(Debug, Clone, Default)]
pub struct XmlToolCallRecovery;

impl XmlToolCallRecovery {
    pub fn recover(text: &str) -> Option<ToolCall> {
        for tag in TAGS {
            let open = format!("<{tag}>");
            let close = format!("</{tag}>");
            let Some(start) = text.find(&open) else {
                continue;
            };
            let Some(end) = text[start..].find(&close) else {
                continue;
            };
            let body = text[start + open.len()..start + end].trim();
            if let Some(call) = parse_call_body(body) {
                return Some(call);
            }
        }
        if let Some(call) = parse_split_shape(text) {
            return Some(call);
        }
        None
    }
}

fn parse_call_body(body: &str) -> Option<ToolCall> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    let json = strip_fence(trimmed);
    let value: Value = serde_json::from_str(&json).ok()?;
    call_from_value(&value)
}

fn parse_split_shape(text: &str) -> Option<ToolCall> {
    let name_start = text.find("<name>")?;
    let name_end = text[name_start..].find("</name>")?;
    let name = text[name_start + 6..name_start + name_end]
        .trim()
        .to_string();
    if name.is_empty() {
        return None;
    }
    let arguments_start = text.find("<arguments>")?;
    let arguments_end = text[arguments_start..].find("</arguments>")?;
    let raw = text[arguments_start + 11..arguments_start + arguments_end].trim();
    let arguments: Value = if raw.is_empty() {
        Value::Object(serde_json::Map::new())
    } else {
        serde_json::from_str(&strip_fence(raw)).unwrap_or(Value::Object(serde_json::Map::new()))
    };
    Some(ToolCall {
        id: "recovered".to_string(),
        name,
        arguments,
    })
}

fn call_from_value(value: &Value) -> Option<ToolCall> {
    let object = value.as_object()?;
    let name = object
        .get("name")
        .or_else(|| object.get("tool"))
        .or_else(|| object.get("tool_name"))
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if name.is_empty() {
        return None;
    }
    let arguments = object
        .get("arguments")
        .or_else(|| object.get("input"))
        .or_else(|| object.get("parameters"))
        .or_else(|| object.get("args"))
        .cloned()
        .unwrap_or(Value::Object(serde_json::Map::new()));
    let arguments = if arguments.is_object() {
        arguments
    } else {
        Value::Object(serde_json::Map::new())
    };
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .map(|value| value.to_string())
        .unwrap_or_else(|| "recovered".to_string());
    Some(ToolCall {
        id,
        name,
        arguments,
    })
}

fn strip_fence(text: &str) -> String {
    let trimmed = text.trim();
    if !trimmed.starts_with("```") {
        return trimmed.to_string();
    }
    let without_open = trimmed.trim_start_matches("```");
    let without_open = without_open
        .strip_prefix("json")
        .or_else(|| without_open.strip_prefix("JSON"))
        .unwrap_or(without_open);
    let without_close = without_open.trim_end_matches("```");
    without_close.trim().to_string()
}

impl SelfHealDetector for XmlToolCallRecovery {
    fn name(&self) -> &'static str {
        "xml_tool_call_recovery"
    }

    fn inspect(&self, context: &SelfHealContext<'_>) -> Option<SelfHealAction> {
        if !context.tool_calls.is_empty() {
            return None;
        }
        let call = XmlToolCallRecovery::recover(context.text)?;
        Some(SelfHealAction::RecoverToolCall { call })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_wrapped_json_call_is_recovered() {
        let text = r#"<tool_call>{"name": "fs_read", "arguments": {"path": "a.rs"}}</tool_call>"#;
        let call = XmlToolCallRecovery::recover(text).expect("recovered");
        assert_eq!(call.name, "fs_read");
        assert_eq!(call.arguments, json!({"path": "a.rs"}));
    }

    #[test]
    fn a_fenced_call_is_recovered() {
        let text = "<tool_call>```json\n{\"name\": \"fs_grep\", \"arguments\": {\"pattern\": \"x\"}}\n```</tool_call>";
        let call = XmlToolCallRecovery::recover(text).expect("recovered");
        assert_eq!(call.name, "fs_grep");
        assert_eq!(call.arguments, json!({"pattern": "x"}));
    }

    #[test]
    fn the_function_call_shape_is_recovered() {
        let text = r#"<function_calls><function_call>{"name": "fs_find", "arguments": {"query": "x"}}</function_call></function_calls>"#;
        let call = XmlToolCallRecovery::recover(text).expect("recovered");
        assert_eq!(call.name, "fs_find");
    }

    #[test]
    fn the_split_name_and_arguments_shape_is_recovered() {
        let text = "<name>fs_read</name><arguments>{\"path\": \"a.rs\"}</arguments>";
        let call = XmlToolCallRecovery::recover(text).expect("recovered");
        assert_eq!(call.name, "fs_read");
        assert_eq!(call.arguments, json!({"path": "a.rs"}));
    }

    #[test]
    fn a_call_without_arguments_gets_an_empty_object() {
        let text = r#"<tool_call>{"name": "update_plan"}</tool_call>"#;
        let call = XmlToolCallRecovery::recover(text).expect("recovered");
        assert_eq!(call.name, "update_plan");
        assert_eq!(call.arguments, json!({}));
    }

    #[test]
    fn ordinary_text_is_not_recovered() {
        assert!(XmlToolCallRecovery::recover("The answer is 42.").is_none());
    }

    #[test]
    fn the_detector_does_not_fire_when_a_structured_call_exists() {
        let detector = XmlToolCallRecovery;
        let calls = vec![ToolCall {
            id: "c".into(),
            name: "fs_read".into(),
            arguments: json!({}),
        }];
        let text = r#"<tool_call>{"name": "fs_read", "arguments": {}}</tool_call>"#;
        let context = SelfHealContext {
            text,
            tool_calls: &calls,
            iteration: 0,
            previous_tool_keys: &[],
            current_tool_key: None,
        };
        assert!(detector.inspect(&context).is_none());
    }
}
