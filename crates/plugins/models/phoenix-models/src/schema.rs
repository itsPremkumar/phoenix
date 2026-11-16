use std::collections::BTreeSet;

use phoenix_core::ProviderKind;
use serde_json::{Map, Value};

pub const MAX_REF_DEPTH: usize = 8;

pub const MAX_SCHEMA_NODES: usize = 512;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NormalizationReport {
    pub removed_keywords: BTreeSet<String>,
    pub resolved_refs: Vec<String>,
    pub collapsed_branches: usize,
    pub merged_branches: usize,
    pub dropped_strictness: usize,
}

impl NormalizationReport {
    pub fn is_clean(&self) -> bool {
        self.removed_keywords.is_empty()
            && self.resolved_refs.is_empty()
            && self.collapsed_branches == 0
            && self.merged_branches == 0
            && self.dropped_strictness == 0
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if !self.removed_keywords.is_empty() {
            parts.push(format!(
                "removed {}",
                self.removed_keywords
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !self.resolved_refs.is_empty() {
            parts.push(format!(
                "resolved {} reference(s)",
                self.resolved_refs.len()
            ));
        }
        if self.collapsed_branches > 0 {
            parts.push(format!("collapsed {}", self.collapsed_branches));
        }
        if self.merged_branches > 0 {
            parts.push(format!("merged {}", self.merged_branches));
        }
        if self.dropped_strictness > 0 {
            parts.push(format!("dropped strictness on {}", self.dropped_strictness));
        }
        if parts.is_empty() {
            "unchanged".to_string()
        } else {
            parts.join("; ")
        }
    }
}

pub fn normalize(schema: &Value, provider: ProviderKind) -> (Value, NormalizationReport) {
    let mut report = NormalizationReport::default();
    let mut budget = MAX_SCHEMA_NODES;
    let root = schema.as_object().cloned().unwrap_or_default();
    let normalized = normalize_node(schema, &root, provider, &mut report, &mut budget, 0);
    match normalized {
        Value::Object(map) => {
            let mut object = Map::new();
            object.insert("type".into(), Value::String("object".into()));
            let properties = map
                .get("properties")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            object.insert("properties".into(), properties);
            if let Some(required) = map.get("required") {
                object.insert("required".into(), required.clone());
            }
            if let Some(additional) = map.get("additionalProperties") {
                object.insert("additionalProperties".into(), additional.clone());
            }
            (Value::Object(object), report)
        }
        _ => {
            report.removed_keywords.insert("<non-object schema>".into());
            (
                serde_json::json!({"type": "object", "properties": {}}),
                report,
            )
        }
    }
}

fn normalize_node(
    schema: &Value,
    root: &Map<String, Value>,
    provider: ProviderKind,
    report: &mut NormalizationReport,
    budget: &mut usize,
    depth: usize,
) -> Value {
    if *budget == 0 || depth > 32 {
        return Value::Object(Map::new());
    }
    *budget -= 1;

    let Some(object) = schema.as_object() else {
        return schema.clone();
    };

    let mut source = object.clone();
    if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
        report.resolved_refs.push(reference.to_string());
        source = resolve_reference(reference, root, report, budget, depth);
    }

    let mut result = Map::new();

    if let Some(branches) = source.get("allOf").and_then(Value::as_array) {
        report.merged_branches += branches.len();
        for branch in branches {
            let merged = normalize_node(branch, root, provider, report, budget, depth + 1);
            if let Some(merged) = merged.as_object() {
                merge_into(&mut result, merged);
            }
        }
    }

    if let Some(kind) = source.get("type") {
        result.insert("type".into(), kind.clone());
    }

    for (key, value) in &source {
        if key == "$ref" || key == "allOf" || key == "type" {
            continue;
        }
        if is_annotation(key) {
            report.removed_keywords.insert(key.clone());
            continue;
        }
        match key.as_str() {
            "properties" => {
                let mut properties = Map::new();
                if let Some(map) = value.as_object() {
                    for (name, child) in map {
                        properties.insert(
                            name.clone(),
                            normalize_node(child, root, provider, report, budget, depth + 1),
                        );
                    }
                }
                result.insert(key.clone(), Value::Object(properties));
            }
            "items" => {
                result.insert(
                    key.clone(),
                    normalize_node(value, root, provider, report, budget, depth + 1),
                );
            }
            "oneOf" | "anyOf" => {
                let branches = value.as_array().cloned().unwrap_or_default();
                if branches.is_empty() {
                    continue;
                }
                report.collapsed_branches += branches.len().saturating_sub(1);
                let mut merged: Vec<Map<String, Value>> = Vec::new();
                for branch in &branches {
                    let normalized =
                        normalize_node(branch, root, provider, report, budget, depth + 1);
                    if let Some(object) = normalized.as_object() {
                        merged.push(object.clone());
                    }
                }
                if let Some(union) = merge_branches(&merged) {
                    for (key, value) in union {
                        if key == "type" {
                            continue;
                        }
                        result.entry(key).or_insert(value);
                    }
                    if let Some(kind) = union_type(&merged) {
                        result.insert("type".into(), kind);
                    }
                }
            }
            "additionalProperties" => {
                match value {
                    Value::Bool(false) => {
                        report.dropped_strictness += 1;
                        report
                            .removed_keywords
                            .insert("additionalProperties".into());
                    }
                    Value::Bool(true) => {
                        report
                            .removed_keywords
                            .insert("additionalProperties".into());
                    }
                    other => {
                        result.insert(
                            key.clone(),
                            normalize_node(other, root, provider, report, budget, depth + 1),
                        );
                    }
                }
            }
            "required" | "description" | "enum" | "const" | "default" | "minimum" | "maximum"
            | "exclusiveMinimum" | "exclusiveMaximum" | "minLength" | "maxLength" | "pattern"
            | "minItems" | "maxItems" | "uniqueItems" | "format" | "nullable" => {
                if key == "exclusiveMinimum" || key == "exclusiveMaximum" {
                    report.removed_keywords.insert(key.clone());
                    continue;
                }
                result.insert(key.clone(), value.clone());
            }
            "definitions" | "$defs" => {
                report.removed_keywords.insert(key.clone());
            }
            other => {
                result.insert(other.to_string(), value.clone());
            }
        }
    }

    if !provider_accepts_additional_properties(provider) {
        result.remove("additionalProperties");
    }

    Value::Object(result)
}

fn provider_accepts_additional_properties(provider: ProviderKind) -> bool {
    matches!(
        provider,
        ProviderKind::OpenAiCompatible | ProviderKind::Anthropic
    )
}

fn is_annotation(key: &str) -> bool {
    matches!(
        key,
        "title"
            | "examples"
            | "deprecated"
            | "readOnly"
            | "writeOnly"
            | "$comment"
            | "$schema"
            | "$id"
            | "contentMediaType"
            | "contentEncoding"
            | "default"
            | "description"
    )
}

fn merge_branches(branches: &[Map<String, Value>]) -> Option<Map<String, Value>> {
    if branches.is_empty() {
        return None;
    }
    if branches.len() == 1 {
        return Some(branches[0].clone());
    }
    let mut merged = Map::new();
    let mut properties = Map::new();
    for branch in branches {
        if let Some(map) = branch.get("properties").and_then(Value::as_object) {
            for (name, schema) in map {
                properties
                    .entry(name.clone())
                    .or_insert_with(|| schema.clone());
            }
        }
    }
    if !properties.is_empty() {
        merged.insert("properties".into(), Value::Object(properties));
    }
    let mut required: Option<Vec<String>> = None;
    for branch in branches {
        let names: Vec<String> = branch
            .get("required")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|name| name.to_string())
                    .collect()
            })
            .unwrap_or_default();
        required = Some(match required {
            None => names,
            Some(current) => current
                .into_iter()
                .filter(|name| names.contains(name))
                .collect(),
        });
    }
    if let Some(required) = required {
        if !required.is_empty() {
            merged.insert(
                "required".into(),
                Value::Array(required.into_iter().map(Value::String).collect()),
            );
        }
    }
    if let Some(description) = branches
        .iter()
        .find_map(|branch| branch.get("description").cloned())
    {
        merged.insert("description".into(), description);
    }
    Some(merged)
}

fn union_type(branches: &[Map<String, Value>]) -> Option<Value> {
    let mut kind: Option<Value> = None;
    for branch in branches {
        let Some(candidate) = branch.get("type") else {
            return None;
        };
        match &kind {
            None => kind = Some(candidate.clone()),
            Some(existing) if existing == candidate => {}
            Some(_) => return None,
        }
    }
    kind
}

fn merge_into(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        match key.as_str() {
            "properties" => {
                let entry = target
                    .entry("properties".to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let (Some(target), Some(source)) = (entry.as_object_mut(), value.as_object()) {
                    for (name, child) in source {
                        target.entry(name.clone()).or_insert_with(|| child.clone());
                    }
                }
            }
            "required" => {
                let entry = target
                    .entry("required".to_string())
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let (Some(target), Some(source)) = (entry.as_array_mut(), value.as_array()) {
                    for name in source {
                        if !target.contains(name) {
                            target.push(name.clone());
                        }
                    }
                }
            }
            "type" => {
                target.insert("type".to_string(), value.clone());
            }
            _ => {
                target.entry(key.clone()).or_insert_with(|| value.clone());
            }
        }
    }
}

fn resolve_reference(
    reference: &str,
    root: &Map<String, Value>,
    report: &mut NormalizationReport,
    budget: &mut usize,
    depth: usize,
) -> Map<String, Value> {
    let pointer = reference.strip_prefix("#/").unwrap_or(reference);
    let mut current = Value::Object(root.clone());
    for segment in pointer.split('/') {
        let segment = segment.replace("~1", "/").replace("~0", "~");
        match current.get(&segment) {
            Some(next) => current = next.clone(),
            None => {
                report.removed_keywords.insert(format!("$ref:{reference}"));
                return Map::new();
            }
        }
    }
    current.as_object().cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_object_schema_survives_unchanged() {
        let schema = json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path"]
        });
        let (normalized, report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        assert_eq!(normalized["type"], "object");
        assert_eq!(normalized["properties"]["path"]["type"], "string");
        assert_eq!(normalized["required"], json!(["path"]));
        assert!(report.is_clean(), "{}", report.summary());
    }

    #[test]
    fn a_reference_is_resolved() {
        let schema = json!({
            "type": "object",
            "$defs": {"Path": {"type": "string"}},
            "properties": {"path": {"$ref": "#/$defs/Path"}}
        });
        let (normalized, report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        assert_eq!(normalized["properties"]["path"]["type"], "string");
        assert_eq!(report.resolved_refs, vec!["#/$defs/Path".to_string()]);
    }

    #[test]
    fn a_dangling_reference_becomes_an_empty_schema() {
        let schema = json!({
            "type": "object",
            "properties": {"path": {"$ref": "#/$defs/Missing"}}
        });
        let (normalized, _report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        assert!(normalized["properties"]["path"].get("$ref").is_none());
    }

    #[test]
    fn one_of_merges_into_a_permissive_union() {
        let schema = json!({
            "type": "object",
            "properties": {
                "value": {"oneOf": [{"type": "string"}, {"type": "number"}]}
            }
        });
        let (normalized, report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        let value = &normalized["properties"]["value"];
        assert!(value.get("type").is_none());
        assert_eq!(report.collapsed_branches, 1);
    }

    #[test]
    fn a_union_keeps_the_type_the_branches_agree_on() {
        let schema = json!({
            "type": "object",
            "properties": {
                "value": {"oneOf": [{"type": "string"}, {"type": "string", "maxLength": 8}]}
            }
        });
        let (normalized, _report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        assert_eq!(normalized["properties"]["value"]["type"], "string");
    }

    #[test]
    fn a_union_keeps_every_branchs_properties() {
        let schema = json!({
            "type": "object",
            "properties": {
                "value": {"oneOf": [
                    {"type": "object", "properties": {"a": {"type": "string"}}},
                    {"type": "object", "properties": {"b": {"type": "number"}}}
                ]}
            }
        });
        let (normalized, _report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        let value = &normalized["properties"]["value"];
        assert!(value["properties"]["a"].is_object());
        assert!(value["properties"]["b"].is_object());
    }

    #[test]
    fn all_of_is_merged() {
        let schema = json!({
            "type": "object",
            "allOf": [
                {"properties": {"a": {"type": "string"}}, "required": ["a"]},
                {"properties": {"b": {"type": "string"}}, "required": ["b"]}
            ]
        });
        let (normalized, report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        assert_eq!(normalized["properties"]["a"]["type"], "string");
        assert_eq!(normalized["properties"]["b"]["type"], "string");
        assert_eq!(report.merged_branches, 2);
    }

    #[test]
    fn annotations_are_removed() {
        let schema = json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "title": "Path", "examples": ["a"], "$comment": "x"}
            }
        });
        let (normalized, report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        let property = &normalized["properties"]["path"];
        assert!(property.get("title").is_none());
        assert!(property.get("examples").is_none());
        assert!(report.removed_keywords.contains("title"));
    }

    #[test]
    fn strictness_is_dropped_rather_than_ignored() {
        let schema = json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "additionalProperties": false
        });
        let (normalized, report) = normalize(&schema, ProviderKind::Ollama);
        assert!(normalized.get("additionalProperties").is_none());
        assert_eq!(report.dropped_strictness, 1);
    }

    #[test]
    fn a_non_object_schema_becomes_an_object() {
        let schema = json!({"type": "string"});
        let (normalized, _report) = normalize(&schema, ProviderKind::OpenAiCompatible);
        assert_eq!(normalized["type"], "object");
        assert!(normalized["properties"].is_object());
    }

    #[test]
    fn the_report_summarizes_itself() {
        let report = NormalizationReport {
            removed_keywords: ["title".to_string()].into_iter().collect(),
            ..Default::default()
        };
        assert!(report.summary().contains("title"));
    }
}
