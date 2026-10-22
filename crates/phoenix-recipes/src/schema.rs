//! A bounded JSON Schema validator.
//!
//! Phoenix validates a *declared* schema before it asks a model to satisfy it, and validates
//! the model's *answer* against the same schema afterwards. Both uses need the same
//! guarantee, and neither needs the whole specification.
//!
//! The supported subset is: `type` (including a list), `properties`, `required`,
//! `additionalProperties`, `items`, `enum`, `const`, `minimum`, `maximum`, `exclusiveMinimum`,
//! `exclusiveMaximum`, `minLength`, `maxLength`, `pattern`, `minItems`, `maxItems`,
//! `minProperties`, `maxProperties`, `anyOf`, `oneOf`, `allOf` and `not`.
//!
//! Anything a schema says that this validator does not understand is **ignored**, never
//! treated as a failure. A schema with an unsupported keyword still validates the parts this
//! validator understands, so adding a keyword upstream cannot silently break a recipe.
//!
//! The one thing that is *not* ignored is a malformed schema: `validate_schema` reports the
//! problem, so a recipe cannot declare a schema that could never be satisfied.

use regex::Regex;
use serde_json::Value;

/// A schema validation failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaViolation {
    /// The path to the offending value, e.g. `$.items[0].name`.
    pub path: String,
    /// What is wrong.
    pub message: String,
}

impl std::fmt::Display for SchemaViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.path, self.message)
    }
}

/// Check that a schema is well-formed, reporting the first problem found.
pub fn validate_schema(schema: &Value) -> Result<(), String> {
    let mut violations = Vec::new();
    check_schema(schema, "#", &mut violations);
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations
            .into_iter()
            .map(|violation| violation.to_string())
            .collect::<Vec<_>>()
            .join("; "))
    }
}

fn check_schema(schema: &Value, path: &str, violations: &mut Vec<SchemaViolation>) {
    let Some(object) = schema.as_object() else {
        return;
    };
    if let Some(expected) = object.get("type") {
        let valid = match expected {
            Value::String(name) => is_known_type(name),
            Value::Array(names) => names
                .iter()
                .all(|name| name.as_str().map(is_known_type).unwrap_or(false)),
            _ => false,
        };
        if !valid {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: format!("`type` must name a known JSON type, got {expected}"),
            });
        }
    }
    if let Some(pattern) = object.get("pattern").and_then(Value::as_str) {
        if Regex::new(pattern).is_err() {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: format!("`pattern` is not a valid regular expression: {pattern}"),
            });
        }
    }
    if let Some(properties) = object.get("properties").and_then(Value::as_object) {
        for (name, child) in properties {
            check_schema(child, &format!("{path}.{name}"), violations);
        }
    }
    if let Some(items) = object.get("items") {
        check_schema(items, &format!("{path}[]"), violations);
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(list) = object.get(key).and_then(Value::as_array) {
            for (index, child) in list.iter().enumerate() {
                check_schema(child, &format!("{path}.{key}[{index}]"), violations);
            }
        }
    }
}

fn is_known_type(name: &str) -> bool {
    matches!(
        name,
        "object" | "array" | "string" | "number" | "integer" | "boolean" | "null"
    )
}

/// Validate a value against a schema, collecting every violation.
pub fn validate(value: &Value, schema: &Value) -> Vec<SchemaViolation> {
    let mut violations = Vec::new();
    check_value(value, schema, "$", &mut violations);
    violations
}

/// Validate a value against a schema, returning the first violation as an error string.
pub fn validate_or_error(value: &Value, schema: &Value) -> Result<(), String> {
    let violations = validate(value, schema);
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations
            .into_iter()
            .map(|violation| violation.to_string())
            .collect::<Vec<_>>()
            .join("; "))
    }
}

fn check_value(value: &Value, schema: &Value, path: &str, violations: &mut Vec<SchemaViolation>) {
    let Some(object) = schema.as_object() else {
        // A boolean schema: `true` accepts everything, `false` accepts nothing.
        if schema == &Value::Bool(false) {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: "the schema rejects every value".into(),
            });
        }
        return;
    };

    if let Some(expected) = object.get("type") {
        if !type_matches(value, expected) {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: format!(
                    "expected type {}, got {}",
                    describe_type(expected),
                    json_type(value)
                ),
            });
            // A wrong type makes the rest of the checks meaningless.
            return;
        }
    }

    if let Some(Value::Array(allowed)) = object.get("enum") {
        if !allowed.contains(value) {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: format!("value is not one of the {allowed:?}"),
            });
        }
    }

    if let Some(expected) = object.get("const") {
        if value != expected {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: format!("value must be {expected}"),
            });
        }
    }

    if let Some(number) = value.as_f64() {
        if let Some(minimum) = object.get("minimum").and_then(Value::as_f64) {
            if number < minimum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("value {number} is below the minimum {minimum}"),
                });
            }
        }
        if let Some(maximum) = object.get("maximum").and_then(Value::as_f64) {
            if number > maximum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("value {number} is above the maximum {maximum}"),
                });
            }
        }
        if let Some(minimum) = object.get("exclusiveMinimum").and_then(Value::as_f64) {
            if number <= minimum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("value {number} must be greater than {minimum}"),
                });
            }
        }
        if let Some(maximum) = object.get("exclusiveMaximum").and_then(Value::as_f64) {
            if number >= maximum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("value {number} must be less than {maximum}"),
                });
            }
        }
    }

    if let Some(text) = value.as_str() {
        let length = text.chars().count() as u64;
        if let Some(minimum) = object.get("minLength").and_then(Value::as_u64) {
            if length < minimum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("string is shorter than {minimum} characters"),
                });
            }
        }
        if let Some(maximum) = object.get("maxLength").and_then(Value::as_u64) {
            if length > maximum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("string is longer than {maximum} characters"),
                });
            }
        }
        if let Some(pattern) = object.get("pattern").and_then(Value::as_str) {
            if let Ok(regex) = Regex::new(pattern) {
                if !regex.is_match(text) {
                    violations.push(SchemaViolation {
                        path: path.to_string(),
                        message: format!("string does not match `{pattern}`"),
                    });
                }
            }
        }
    }

    if let Some(items) = value.as_array() {
        let length = items.len() as u64;
        if let Some(minimum) = object.get("minItems").and_then(Value::as_u64) {
            if length < minimum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("array has fewer than {minimum} items"),
                });
            }
        }
        if let Some(maximum) = object.get("maxItems").and_then(Value::as_u64) {
            if length > maximum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("array has more than {maximum} items"),
                });
            }
        }
        if let Some(item_schema) = object.get("items") {
            for (index, item) in items.iter().enumerate() {
                check_value(item, item_schema, &format!("{path}[{index}]"), violations);
            }
        }
    }

    if let Some(map) = value.as_object() {
        let length = map.len() as u64;
        if let Some(minimum) = object.get("minProperties").and_then(Value::as_u64) {
            if length < minimum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("object has fewer than {minimum} properties"),
                });
            }
        }
        if let Some(maximum) = object.get("maxProperties").and_then(Value::as_u64) {
            if length > maximum {
                violations.push(SchemaViolation {
                    path: path.to_string(),
                    message: format!("object has more than {maximum} properties"),
                });
            }
        }
        if let Some(required) = object.get("required").and_then(Value::as_array) {
            for name in required.iter().filter_map(Value::as_str) {
                if !map.contains_key(name) {
                    violations.push(SchemaViolation {
                        path: path.to_string(),
                        message: format!("missing required property `{name}`"),
                    });
                }
            }
        }
        let properties = object.get("properties").and_then(Value::as_object);
        if let Some(properties) = properties {
            for (name, child) in properties {
                if let Some(child_value) = map.get(name) {
                    check_value(child_value, child, &format!("{path}.{name}"), violations);
                }
            }
        }
        match object.get("additionalProperties") {
            Some(Value::Bool(false)) => {
                for name in map.keys() {
                    if properties
                        .map(|props| !props.contains_key(name))
                        .unwrap_or(true)
                    {
                        violations.push(SchemaViolation {
                            path: path.to_string(),
                            message: format!("property `{name}` is not allowed"),
                        });
                    }
                }
            }
            Some(schema @ Value::Object(_)) => {
                for (name, child_value) in map {
                    if properties
                        .map(|props| !props.contains_key(name))
                        .unwrap_or(true)
                    {
                        check_value(child_value, schema, &format!("{path}.{name}"), violations);
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(list) = object.get("allOf").and_then(Value::as_array) {
        for (index, child) in list.iter().enumerate() {
            check_value(value, child, &format!("{path}.allOf[{index}]"), violations);
        }
    }
    if let Some(list) = object.get("anyOf").and_then(Value::as_array) {
        let satisfied = list.iter().any(|child| validate(value, child).is_empty());
        if !satisfied {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: "value does not satisfy any of the `anyOf` schemas".into(),
            });
        }
    }
    if let Some(list) = object.get("oneOf").and_then(Value::as_array) {
        let matches = list
            .iter()
            .filter(|child| validate(value, child).is_empty())
            .count();
        if matches != 1 {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: format!("value satisfies {matches} of the `oneOf` schemas, expected 1"),
            });
        }
    }
    if let Some(child) = object.get("not") {
        if validate(value, child).is_empty() {
            violations.push(SchemaViolation {
                path: path.to_string(),
                message: "value matches a schema it must not match".into(),
            });
        }
    }
}

fn type_matches(value: &Value, expected: &Value) -> bool {
    match expected {
        Value::String(name) => matches_single_type(value, name),
        Value::Array(names) => names.iter().any(|name| {
            name.as_str()
                .map(|name| matches_single_type(value, name))
                .unwrap_or(false)
        }),
        _ => true,
    }
}

fn matches_single_type(value: &Value, name: &str) -> bool {
    match name {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        _ => true,
    }
}

fn describe_type(expected: &Value) -> String {
    match expected {
        Value::String(name) => name.clone(),
        Value::Array(names) => names
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" or "),
        other => other.to_string(),
    }
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(number) => {
            if number.is_i64() || number.is_u64() {
                "integer"
            } else {
                "number"
            }
        }
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_matching_object_validates() {
        let schema = json!({
            "type": "object",
            "properties": {"name": {"type": "string"}, "age": {"type": "integer"}},
            "required": ["name"]
        });
        assert!(validate(&json!({"name": "x", "age": 3}), &schema).is_empty());
    }

    #[test]
    fn a_missing_required_property_is_reported() {
        let schema = json!({"type": "object", "required": ["name"]});
        let violations = validate(&json!({}), &schema);
        assert_eq!(violations.len(), 1);
        assert!(violations[0]
            .message
            .contains("missing required property `name`"));
    }

    #[test]
    fn a_wrong_type_is_reported_with_the_path() {
        let schema = json!({
            "type": "object",
            "properties": {"items": {"type": "array", "items": {"type": "string"}}}
        });
        let violations = validate(&json!({"items": [1]}), &schema);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].path, "$.items[0]");
    }

    #[test]
    fn additional_properties_false_is_enforced() {
        let schema = json!({
            "type": "object",
            "properties": {"name": {"type": "string"}},
            "additionalProperties": false
        });
        let violations = validate(&json!({"name": "x", "extra": 1}), &schema);
        assert_eq!(violations.len(), 1);
        assert!(violations[0].message.contains("`extra` is not allowed"));
    }

    #[test]
    fn an_unsupported_keyword_is_ignored() {
        let schema = json!({"type": "string", "patternProperties": {"^x-": {"type": "string"}}});
        assert!(validate(&json!("anything"), &schema).is_empty());
    }

    #[test]
    fn a_malformed_schema_is_reported() {
        let error = validate_schema(&json!({"type": "not-a-type"})).expect_err("invalid");
        assert!(error.contains("known JSON type"));
    }

    #[test]
    fn a_bad_pattern_is_reported() {
        let error =
            validate_schema(&json!({"type": "string", "pattern": "([a-z"})).expect_err("invalid");
        assert!(error.contains("not a valid regular expression"));
    }

    #[test]
    fn one_of_requires_exactly_one_match() {
        let schema = json!({"oneOf": [{"type": "string"}, {"type": "number"}]});
        assert!(validate(&json!("x"), &schema).is_empty());
        assert_eq!(validate(&json!(true), &schema).len(), 1);
    }

    #[test]
    fn bounds_are_enforced() {
        let schema = json!({"type": "integer", "minimum": 1, "maximum": 10});
        assert!(validate(&json!(5), &schema).is_empty());
        assert_eq!(validate(&json!(0), &schema).len(), 1);
        assert_eq!(validate(&json!(11), &schema).len(), 1);
    }

    #[test]
    fn string_lengths_are_enforced() {
        let schema = json!({"type": "string", "minLength": 2, "maxLength": 4});
        assert!(validate(&json!("abc"), &schema).is_empty());
        assert_eq!(validate(&json!("a"), &schema).len(), 1);
    }
}
