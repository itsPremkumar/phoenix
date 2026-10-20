//! The `tool_search` tool: the way a model reaches a tool whose schema was withheld.
//!
//! With tiering on, only the core tools are sent with the request. A model that needs
//! something else calls `tool_search` with a short description, and the matching tool's
//! schema comes back and is activated for the rest of the session.
//!
//! The result is deliberately concrete. The agent gets the tool's name, its description
//! and its input schema — enough to call it — and a note that it is now available. It
//! does not get a vague "found some tools" that leaves the model guessing.

use std::collections::HashSet;
use std::sync::Mutex;

use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use serde_json::{json, Value};

use crate::catalog::{search_tools, TOOL_SEARCH_NAME};

/// The catalog entry for the tool search.
pub fn tool_search_spec() -> ToolSpec {
    ToolSpec::new(
        TOOL_SEARCH_NAME,
        "Find a tool that is available in this session but whose schema is not loaded yet, \
         and load it. Describe what you need in a few words — \"send a telegram photo\", \
         \"schedule a job\", \"parse a spreadsheet\". The matching tool's schema comes back \
         and the tool becomes callable for the rest of the session. Search before you \
         conclude that a capability is missing.",
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "What you want the tool to do; a few words is enough.",
                    "minLength": 2,
                    "maxLength": 200
                },
                "limit": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 10,
                    "description": "How many tools to return; defaults to 5."
                }
            },
            "required": ["query"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(5_000)
    .with_max_output_bytes(32 * 1024)
    .with_categories(&["tools"])
    .with_idempotent(true)
}

/// Search the catalog and activate the tools that match.
///
/// The activated set is shared by every clone of the registry, so a tool the model found
/// once stays available for the rest of the session, across turns.
pub fn execute_tool_search(
    specs: &[ToolSpec],
    query: &str,
    limit: usize,
    active: &Mutex<HashSet<String>>,
) -> ToolOutput {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return ToolOutput::error("`query` must not be empty");
    }
    if trimmed.len() > 200 {
        return ToolOutput::error("`query` must be at most 200 bytes");
    }

    let matches = search_tools(specs, trimmed, limit);
    if matches.is_empty() {
        // An empty result is a real answer, and it needs to be a useful one: the model
        // should be able to tell "no such tool" from "you spelled it wrong".
        let mut output = ToolOutput::error(format!(
            "no tool matches {trimmed:?}. The core tools are always available; the extended \
             tools are listed in the system prompt. Try a shorter description of the task."
        ));
        output.structured = Some(json!({"query": trimmed, "matches": []}));
        return output;
    }

    let mut activated: Vec<String> = Vec::new();
    if let Ok(mut set) = active.lock() {
        for spec in &matches {
            if set.insert(spec.name.clone()) {
                activated.push(spec.name.clone());
            }
        }
    }

    let tools: Vec<Value> = matches
        .iter()
        .map(|spec| {
            json!({
                "name": spec.name,
                "description": spec.description,
                "input_schema": spec.input_schema,
                "risk": spec.risk,
                "categories": spec.categories,
            })
        })
        .collect();

    let mut lines = Vec::with_capacity(matches.len() + 2);
    lines.push(format!("Found {} tool(s) for {trimmed:?}:", matches.len()));
    for spec in &matches {
        lines.push(format!("- {}: {}", spec.name, spec.description));
    }
    if !activated.is_empty() {
        lines.push(format!(
            "Loaded and now callable: {}.",
            activated.join(", ")
        ));
    }

    let structured = json!({
        "query": trimmed,
        "matches": tools,
        "activated": activated,
    });
    ToolOutput::ok(lines.join("\n")).with_structured(structured)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::ToolOutput;

    fn spec(name: &str, description: &str) -> ToolSpec {
        ToolSpec::new(
            name,
            description,
            json!({"type": "object", "properties": {"x": {"type": "string"}}}),
            RiskLevel::ReadOnly,
        )
    }

    #[test]
    fn a_search_activates_the_tool_it_found() {
        let specs = vec![spec("cron_manage", "manage scheduled jobs")];
        let active = Mutex::new(HashSet::new());
        let output = execute_tool_search(&specs, "scheduled job", 5, &active);
        assert!(!output.is_error);
        assert!(active.lock().unwrap().contains("cron_manage"));
    }

    #[test]
    fn a_search_that_finds_nothing_says_so_clearly() {
        let specs = vec![spec("cron_manage", "manage scheduled jobs")];
        let active = Mutex::new(HashSet::new());
        let output = execute_tool_search(&specs, "teleport a submarine", 5, &active);
        assert!(output.is_error);
        assert!(output.content.contains("no tool matches"));
    }

    #[test]
    fn an_empty_query_is_refused() {
        let active = Mutex::new(HashSet::new());
        let output = execute_tool_search(&[], "  ", 5, &active);
        assert!(output.is_error);
    }

    #[test]
    fn the_result_carries_the_schema_the_model_needs() {
        let specs = vec![spec("cron_manage", "manage scheduled jobs")];
        let active = Mutex::new(HashSet::new());
        let output = execute_tool_search(&specs, "cron", 5, &active);
        let structured = output.structured.expect("structured output");
        let matches = structured["matches"].as_array().expect("matches");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0]["name"], "cron_manage");
        assert!(matches[0]["input_schema"].is_object());
    }
}
