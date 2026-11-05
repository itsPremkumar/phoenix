//! The `tool_search` extension: deferred tools are not advertised in the
//! prompt; the model searches for them and loads them mid-run. Loaded tools
//! are recorded in `px.agent.tools_loaded` (with a committed `px.system`
//! delta), so they survive compaction.

use std::sync::Arc;

use phoenix_durable_core::doc::{AgentConfig, DOC_AGENT};
use phoenix_durable_core::entry::{Entry, EntryData};
use phoenix_durable_core::registry::{
    Callers, DurableTool, ExtensionSpec, ReplayPolicy, ToolApi, ToolControl, ToolEnv, ToolFailure,
    ToolFailureKind, ToolResult,
};
use phoenix_durable_core::Ctx;
use serde_json::json;

/// Create the `tool_search` extension. Install it alongside any extensions
/// carrying `deferred: true` tools.
pub fn tool_search_extension() -> ExtensionSpec {
    let search = DurableTool {
        name: "tool_search".to_string(),
        description: "Search for deferred tools by keyword and load them into this conversation. \
                      Use this when a capability seems missing from your tool list."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "Keyword to search tool names and descriptions." }
            },
            "required": ["query"]
        }),
        replay: ReplayPolicy::Safe,
        callers: Callers::MODEL,
        deferred: false,
        structured_output_schema: None,
        execute: Arc::new(|_env: ToolEnv, args, api: ToolApi, ctx: Ctx| {
            Box::pin(async move {
                let query = args
                    .get("query")
                    .and_then(|q| q.as_str())
                    .unwrap_or_default()
                    .to_lowercase();
                if query.is_empty() {
                    return Err(ToolFailure {
                        kind: ToolFailureKind::InvalidArgs,
                        message: "query must not be empty".into(),
                        partial_output: None,
                    });
                }
                let Some(registry) = api.registry() else {
                    return Err(ToolFailure {
                        kind: ToolFailureKind::Error,
                        message: "no registry available".into(),
                        partial_output: None,
                    });
                };

                let matches: Vec<(String, String)> = registry
                    .names()
                    .iter()
                    .filter_map(|ext| registry.get(ext))
                    .flat_map(|ext| ext.tools.clone())
                    .filter(|tool| tool.deferred)
                    .filter(|tool| {
                        tool.name.to_lowercase().contains(&query)
                            || tool.description.to_lowercase().contains(&query)
                    })
                    .map(|tool| (tool.name.clone(), tool.description.clone()))
                    .take(20)
                    .collect();

                if matches.is_empty() {
                    return Ok(ToolResult {
                        output: "No deferred tools matched the query.".to_string(),
                        ..ToolResult::default()
                    });
                }

                // Merge into the current agent config, then commit the update
                // plus the positional px.system delta in one atomic commit.
                let mut agent: AgentConfig = api
                    .doc(DOC_AGENT)
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let mut newly_loaded: Vec<String> = Vec::new();
                for (name, _) in &matches {
                    if !agent.tools_loaded.contains(name) {
                        agent.tools_loaded.push(name.clone());
                        newly_loaded.push(name.clone());
                    }
                }
                let conversation_id = api.conversation_id();
                let doc = match serde_json::to_value(&agent) {
                    Ok(doc) => doc,
                    Err(e) => {
                        return Err(ToolFailure {
                            kind: ToolFailureKind::Error,
                            message: format!("agent serialization failed: {e}"),
                            partial_output: None,
                        });
                    }
                };
                let loaded = newly_loaded.clone();
                api.commit(
                    Box::new(move |tx| {
                        tx.doc_set(&conversation_id, DOC_AGENT, doc);
                        tx.entry(
                            &conversation_id,
                            Entry::SYSTEM,
                            EntryData::System {
                                about: "tools".into(),
                                detail: json!({ "loaded": loaded }),
                            },
                        );
                        Ok(())
                    }),
                    &ctx,
                )
                .await
                .map_err(|e| ToolFailure {
                    kind: ToolFailureKind::Error,
                    message: format!("tool load commit failed: {e}"),
                    partial_output: None,
                })?;

                let lines: Vec<String> = matches
                    .iter()
                    .map(|(name, description)| format!("- {name}: {description}"))
                    .collect();
                Ok(ToolResult {
                    output: format!(
                        "Loaded {} deferred tool(s):\n{}",
                        newly_loaded.len(),
                        lines.join("\n")
                    ),
                    structured: Some(json!({ "loaded": newly_loaded })),
                    details: None,
                    control: ToolControl::default(),
                })
            })
        }),
    };

    ExtensionSpec {
        name: "phoenix.durable.tool_search".to_string(),
        tools: vec![Arc::new(search)],
        sections: Vec::new(),
        hooks: Default::default(),
        tasks: Vec::new(),
    }
}
