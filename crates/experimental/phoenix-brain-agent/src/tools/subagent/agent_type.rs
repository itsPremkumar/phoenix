use crate::tools::catalog;
use crate::tools::registry::ToolRegistry;
use crate::tools::tool_search::ToolSearchTool;
use std::sync::Arc;

pub const ALWAYS_EXCLUDED: &[&str] = &[
    "spawn_agent",
    "resume_agent",
    "wait_agent",
    "send_input",
    "close_agent",
    "team_create",
    "team_delete",
    "team_broadcast",
    "evolve",
    "session_notify",
    "suggest_options",
];

pub fn build_child_registry(parent: &ToolRegistry) -> Arc<ToolRegistry> {
    let child = Arc::new(ToolRegistry::new());

    for name in parent.list_tools() {
        if ALWAYS_EXCLUDED.contains(&name.as_str()) {
            continue;
        }

        if name == catalog::TOOL_SEARCH_NAME {
            child.register(Arc::new(ToolSearchTool::new(&child)));
            continue;
        }

        if let Some(tool) = parent.get(&name) {
            child.register(tool);
        }
    }

    child
}

pub fn map_deprecated_agent_type(raw: &str) -> Result<bool, String> {
    match raw.trim().to_lowercase().as_str() {
        "explore" | "search" | "find" | "research" | "web" | "lookup" => Ok(true),
        "general" | "plan" | "architect" | "design" | "code" | "implement" | "write" => Ok(false),
        other => Err(format!(
            "Unknown agent_type '{other}'. Typed agent roles were removed \
             (#1173); pass read_only=true/false explicitly instead."
        )),
    }
}
