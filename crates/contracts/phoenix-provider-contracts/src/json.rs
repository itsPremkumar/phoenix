/// # Errors
///
/// Returns [`serde_json::Error`] when the input is not valid JSON even after
/// truncation and control-character repair.
pub fn safely_parse_json(s: &str) -> Result<serde_json::Value, serde_json::Error> {
    if let Ok(value) = serde_json::from_str(s) { Ok(value) } else {
        for candidate in [
            repair_truncated_json(s),
            json_escape_control_chars_in_string(s),
        ] {
            if let Ok(value) = serde_json::from_str(&candidate) {
                return Ok(value);
            }
        }

        let repaired = repair_truncated_json(&json_escape_control_chars_in_string(s));
        serde_json::from_str(&repaired)
    }
}

fn repair_truncated_json(s: &str) -> String {
    let mut repaired = String::with_capacity(s.len() + 8);
    let mut in_string = false;
    let mut escape_next = false;
    let mut closers = Vec::new();

    for c in s.chars() {
        repaired.push(c);

        if in_string {
            if escape_next {
                escape_next = false;
                continue;
            }

            match c {
                '\\' => escape_next = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }

        match c {
            '"' => in_string = true,
            '{' => closers.push('}'),
            '[' => closers.push(']'),
            '}' | ']' if closers.last() == Some(&c) => {
                closers.pop();
            }
            _ => {}
        }
    }

    if in_string {
        if escape_next {
            repaired.push('\\');
        }
        repaired.push('"');
    }

    while let Some(closer) = closers.pop() {
        repaired.push(closer);
    }

    repaired
}

#[must_use]
pub fn json_escape_control_chars_in_string(s: &str) -> String {
    use std::fmt::Write as _;

    let mut r = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{0000}'..='\u{001F}' => {
                match c {
                    '\u{0008}' => r.push_str("\\b"),
                    '\u{000C}' => r.push_str("\\f"),
                    '\n' => r.push_str("\\n"),
                    '\r' => r.push_str("\\r"),
                    '\t' => r.push_str("\\t"),
                    _ => {
                        let _ = write!(r, "\\u{:04x}", u32::from(c));
                    }
                }
            }
            _ => r.push(c),
        }
    }
    r
}

#[must_use]
pub fn looks_truncated(args: &str) -> bool {
    let trimmed = args.trim_end();
    if trimmed.is_empty() {
        return false;
    }

    let mut in_string = false;
    let mut escape_next = false;
    let mut depth = Vec::new();

    for c in trimmed.chars() {
        if in_string {
            if escape_next {
                escape_next = false;
            } else {
                match c {
                    '\\' => escape_next = true,
                    '"' => in_string = false,
                    _ => {}
                }
            }
            continue;
        }

        match c {
            '"' => in_string = true,
            '{' => depth.push('}'),
            '[' => depth.push(']'),
            '}' | ']' => {
                if depth.last() == Some(&c) {
                    depth.pop();
                } else {
                    return true;
                }
            }
            _ => {}
        }
    }

    in_string || escape_next || !depth.is_empty()
}

#[must_use]
pub fn truncation_error_message(args: &str) -> Option<String> {
    if args.is_empty() {
        return None;
    }

    if serde_json::from_str::<serde_json::Value>(args).is_ok() {
        return None;
    }

    let trimmed = args.trim_end();
    let is_truncated = looks_truncated(trimmed);

    let snippet = {
        let len = trimmed.chars().count();
        if len > 80 {
            let s: String = trimmed
                .chars()
                .rev()
                .take(80)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!("…{s}")
        } else {
            trimmed.to_string()
        }
    };

    let guidance = if is_truncated {
        "The model's response was truncated — it hit the output token limit while generating this tool call. \
         Try increasing max_tokens for this provider or breaking the task into smaller steps."
    } else {
        "The model produced malformed tool arguments. Try resending your message or breaking the task into smaller steps."
    };

    Some(format!(
        "{guidance}\nReceived {} characters; cut off at: {snippet}",
        trimmed.chars().count()
    ))
}

fn strip_json_wrapper(args: &str) -> Option<&str> {
    let trimmed = args.trim();

    if let Some(rest) = trimmed.strip_prefix("```") {
        let body = rest.strip_suffix("```")?.trim_start();
        let body = body
            .strip_prefix("json")
            .or_else(|| body.strip_prefix("JSON"))
            .unwrap_or(body);
        return Some(body.trim());
    }

    if trimmed.starts_with('<') && !trimmed.starts_with("</") {
        let open_end = trimmed.find('>')?;
        let tag_name = trimmed.get(1..open_end)?.split_whitespace().next()?;
        if tag_name.is_empty()
            || !tag_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return None;
        }
        let closing = format!("</{tag_name}>");
        let body = trimmed
            .get(open_end + 1..)?
            .trim_end()
            .strip_suffix(&closing)?;
        return Some(body.trim());
    }

    None
}

fn unwrap_double_encoded_object(value: serde_json::Value) -> serde_json::Value {
    let serde_json::Value::String(s) = &value else {
        return value;
    };

    let mut current = s.trim().to_string();
    for _ in 0..3 {
        match serde_json::from_str::<serde_json::Value>(&current) {
            Ok(inner @ serde_json::Value::Object(_)) => return inner,
            Ok(serde_json::Value::String(inner)) => current = inner.trim().to_string(),
            _ => break,
        }
    }

    value
}

#[must_use]
pub fn parse_tool_arguments(args: &str) -> Option<serde_json::Value> {
    if args.is_empty() {
        return Some(serde_json::Value::Object(serde_json::Map::new()));
    }

    if let Ok(value) = serde_json::from_str::<serde_json::Value>(args) {
        return Some(unwrap_double_encoded_object(value));
    }

    if let Some(inner) = strip_json_wrapper(args) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(inner) {
            return Some(unwrap_double_encoded_object(value));
        }
        if !looks_truncated(inner) {
            if let Ok(value) = safely_parse_json(inner) {
                return Some(unwrap_double_encoded_object(value));
            }
        }
    }

    if !looks_truncated(args) {
        if let Ok(value) = safely_parse_json(args) {
            return Some(unwrap_double_encoded_object(value));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_safely_parse_json() {
        let valid_json = r#"{"key1": "value1","key2": "value2"}"#;
        let result = safely_parse_json(valid_json).unwrap();
        assert_eq!(result.get("key1").unwrap(), "value1");
        assert_eq!(result.get("key2").unwrap(), "value2");

        let invalid_json = "{\"key1\": \"value1\n\",\"key2\": \"value2\"}";
        let result = safely_parse_json(invalid_json).unwrap();
        assert_eq!(result.get("key1").unwrap(), "value1\n");
        assert_eq!(result.get("key2").unwrap(), "value2");

        let good_json = r#"{"test": "value"}"#;
        let result = safely_parse_json(good_json).unwrap();
        assert_eq!(result.get("test").unwrap(), "value");

        let truncated_json = r#"{"key": "unclosed_string","nested": {"items": [1, 2, 3"#;
        let result = safely_parse_json(truncated_json).unwrap();
        assert_eq!(result.get("key").unwrap(), "unclosed_string");
        assert_eq!(result.get("nested").unwrap().get("items").unwrap(), &json!([1, 2, 3]));

        let dangling_escape_json = String::from(r#"{"path":"abc\"#);
        let result = safely_parse_json(&dangling_escape_json).unwrap();
        assert_eq!(result.get("path").unwrap(), "abc\\");

        let empty_json = "{}";
        let result = safely_parse_json(empty_json).unwrap();
        assert!(result.as_object().unwrap().is_empty());

        let escaped_json = r#"{"key": "value with\nnewline"}"#;
        let result = safely_parse_json(escaped_json).unwrap();
        assert_eq!(result.get("key").unwrap(), "value with\nnewline");
    }

    #[test]
    fn test_json_escape_control_chars_in_string() {
        assert_eq!(
            json_escape_control_chars_in_string("Hello\nWorld"),
            "Hello\\nWorld"
        );
        assert_eq!(
            json_escape_control_chars_in_string("Hello\tWorld"),
            "Hello\\tWorld"
        );
        assert_eq!(
            json_escape_control_chars_in_string("Hello\rWorld"),
            "Hello\\rWorld"
        );

        assert_eq!(
            json_escape_control_chars_in_string("Hello\n\tWorld\r"),
            "Hello\\n\\tWorld\\r"
        );

        assert_eq!(
            json_escape_control_chars_in_string("Hello \"World\""),
            "Hello \"World\""
        );
        assert_eq!(
            json_escape_control_chars_in_string("Hello\\World"),
            "Hello\\World"
        );

        assert_eq!(
            json_escape_control_chars_in_string("{\"message\": \"Hello\nWorld\"}"),
            "{\"message\": \"Hello\\nWorld\"}"
        );

        assert_eq!(
            json_escape_control_chars_in_string("Hello World"),
            "Hello World"
        );

        assert_eq!(
            json_escape_control_chars_in_string("Hello\u{0001}World"),
            "Hello\\u0001World"
        );
    }

    #[test]
    fn test_truncation_error_message_valid_json() {
        assert!(truncation_error_message(r#"{"key":"value"}"#).is_none());
        assert!(truncation_error_message(r"{}").is_none());
        assert!(truncation_error_message(r#"{"a":[1,2],"b":{"c":3}}"#).is_none());
        assert!(truncation_error_message(r"[1,2,3]").is_none());
        assert!(truncation_error_message(r#"{"a":{"b":"c"}}"#).is_none());
        assert!(truncation_error_message("").is_none());
    }

    #[test]
    fn test_looks_truncated_nested_closers() {
        assert!(looks_truncated(r#"{"items":[1,2]"#));
        assert!(looks_truncated(r#"{"patch":{"path":"x"}"#));
        assert!(looks_truncated(
            r##"{"path":"/report.md","content":"# cut"##
        ));
        assert!(looks_truncated(r#"{"key":"val"#));

        assert!(!looks_truncated(r#"{"key":"value"}"#));
        assert!(!looks_truncated(r#"{"a":[1,2],"b":{"c":3}}"#));
        assert!(!looks_truncated(r"[1,2,3]"));
        assert!(!looks_truncated(r#"{"a":{"b":"c"}}"#));
        assert!(!looks_truncated(r"{}"));
        assert!(!looks_truncated(""));
    }

    #[test]
    fn test_parse_tool_arguments_nested_closers_truncated() {
        let case1 = r#"{"items":[1,2]"#;
        assert!(parse_tool_arguments(case1).is_none());

        let case2 = r#"{"patch":{"path":"x"}"#;
        assert!(parse_tool_arguments(case2).is_none());
    }

    #[test]
    fn test_parse_tool_arguments_control_char_recovery() {
        let args = "{\"key\": \"value\nwith newline\"}";
        let parsed = parse_tool_arguments(args).expect("control-char JSON should parse");
        assert_eq!(parsed.get("key").unwrap(), "value\nwith newline");
    }

    #[test]
    fn test_parse_tool_arguments_truncated_fails() {
        let truncated = r##"{"path":"/report.md","content":"# Big report that got cut"##;
        assert!(
            parse_tool_arguments(truncated).is_none(),
            "truncated JSON should NOT parse (would silently invoke tool with truncated content)"
        );
    }

    #[test]
    fn test_parse_tool_arguments_strict_json() {
        let valid = r#"{"key":"value"}"#;
        assert!(parse_tool_arguments(valid).is_some());
        assert!(parse_tool_arguments("").is_some());
    }

    #[test]
    fn test_truncation_error_message_truncated() {
        let truncated = r##"{"path":"/report.md","content":"# Big report that got cut"##;
        let msg =
            truncation_error_message(truncated).expect("truncated args should produce an error");
        assert!(msg.contains("truncated"), "msg: {msg}");
        assert!(
            msg.contains("max_tokens") || msg.contains("smaller steps"),
            "msg: {msg}"
        );
        assert!(msg.contains("cut off at:"), "msg: {msg}");
    }

    #[test]
    fn test_parse_tool_arguments_markdown_fenced() {
        let fenced = "```json\n{\"command\": \"ls\"}\n```";
        let parsed = parse_tool_arguments(fenced).expect("fenced JSON should parse");
        assert_eq!(parsed.get("command").unwrap(), "ls");

        let fenced_no_lang = "```\n{\"command\": \"ls\"}\n```";
        let parsed = parse_tool_arguments(fenced_no_lang).expect("fenced JSON should parse");
        assert_eq!(parsed.get("command").unwrap(), "ls");

        let fenced_inline = "```json{\"command\": \"ls\"}```";
        let parsed = parse_tool_arguments(fenced_inline).expect("fenced JSON should parse");
        assert_eq!(parsed.get("command").unwrap(), "ls");
    }

    #[test]
    fn test_parse_tool_arguments_double_encoded() {
        let double_encoded = r#""{\"command\": \"ls\"}""#;
        let parsed = parse_tool_arguments(double_encoded).expect("double-encoded should parse");
        assert!(parsed.is_object(), "expected object, got {parsed:?}");
        assert_eq!(parsed.get("command").unwrap(), "ls");

        let twice = serde_json::to_string(&serde_json::json!(r#"{"command": "ls"}"#)).unwrap();
        let twice = serde_json::to_string(&serde_json::json!(twice)).unwrap();
        let parsed = parse_tool_arguments(&twice).expect("twice-encoded should parse");
        assert!(parsed.is_object(), "expected object, got {parsed:?}");
        assert_eq!(parsed.get("command").unwrap(), "ls");
    }

    #[test]
    fn test_parse_tool_arguments_xml_wrapped() {
        let wrapped = r#"<tool_call>{"command": "ls"}</tool_call>"#;
        let parsed = parse_tool_arguments(wrapped).expect("xml-wrapped JSON should parse");
        assert_eq!(parsed.get("command").unwrap(), "ls");

        let with_attrs = r#"<tool_call id="1">{"command": "ls"}</tool_call>"#;
        let parsed = parse_tool_arguments(with_attrs).expect("xml-wrapped JSON should parse");
        assert_eq!(parsed.get("command").unwrap(), "ls");
    }

    #[test]
    fn test_parse_tool_arguments_unrecoverable_wrappers_still_fail() {
        assert!(parse_tool_arguments(r#"<a><b>{"x": 1}</b></a>"#).is_none());
        assert!(parse_tool_arguments("```json\n{\"x\": 1}\n``` extra").is_none());
        assert!(parse_tool_arguments(r#"<tool_call>{"x": 1}</other>"#).is_none());
        assert!(parse_tool_arguments(r"</tool_call>").is_none());
        assert!(parse_tool_arguments("```").is_none());
    }

    #[test]
    fn test_parse_tool_arguments_non_object_json_unchanged() {
        assert_eq!(parse_tool_arguments("null"), Some(serde_json::Value::Null));
        assert_eq!(parse_tool_arguments("42"), Some(serde_json::json!(42)));
        assert_eq!(
            parse_tool_arguments("[1, 2]"),
            Some(serde_json::json!([1, 2]))
        );
    }

    #[test]
    fn test_parse_tool_arguments_plain_string_preserved() {
        let plain = r#""hello""#;
        let parsed = parse_tool_arguments(plain).expect("valid JSON string should parse");
        assert_eq!(parsed, serde_json::json!("hello"));
    }

    #[test]
    fn test_parse_tool_arguments_fenced_truncated_still_fails() {
        let truncated = "```json\n{\"path\": \"/report.md\", \"content\": \"# cut";
        assert!(parse_tool_arguments(truncated).is_none());
    }

    #[test]
    fn test_truncation_error_message_malformed() {
        let malformed = r#"{"key": }"#;
        let msg =
            truncation_error_message(malformed).expect("malformed args should produce an error");
        assert!(msg.contains("malformed"), "msg: {msg}");
    }
}
