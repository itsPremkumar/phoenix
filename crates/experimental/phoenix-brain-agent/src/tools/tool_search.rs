use super::error::Result;
use super::registry::ToolRegistry;
use super::r#trait::{Tool, ToolCapability, ToolExecutionContext, ToolResult};
use async_trait::async_trait;
use serde_json::Value;
use std::sync::{Arc, Weak};

const MAX_RESULTS: usize = 8;

pub struct ToolSearchTool {
    registry: Weak<ToolRegistry>,
}

impl ToolSearchTool {
    pub fn new(registry: &Arc<ToolRegistry>) -> Self {
        Self {
            registry: Arc::downgrade(registry),
        }
    }
}

#[async_trait]
impl Tool for ToolSearchTool {
    fn name(&self) -> &str {
        super::catalog::TOOL_SEARCH_NAME
    }

    fn description(&self) -> &str {
        "Discover and activate tools beyond your always-available core set. You start each turn \
         with core tools (file I/O, shell, search, task/plan/context, http, the brain-file loader, \
         config/session basics). For ANYTHING else — browsing/clicking web pages, sending channel \
         messages (Telegram/Discord/Slack/WhatsApp), spawning sub-agents or teams, generating or \
         analyzing images/video, cron jobs, self-improvement/evolve — call this FIRST with \
         a short description of what you need. It returns the matching tools' exact schemas and \
         makes them callable for the rest of this session. If a task needs a tool you don't see, \
         search for it here before saying you can't do it."
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Plain-words description of what you need to do (e.g. 'send a telegram photo', 'click a button on a web page', 'spawn a sub-agent', 'generate an image', 'create a cron job'). May also be a category: browser, channels, agents, media, system, utility."
                }
            },
            "required": ["query"]
        })
    }

    fn capabilities(&self) -> Vec<ToolCapability> {
        vec![]
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult> {
        let query = input
            .get("query")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if query.is_empty() {
            return Ok(ToolResult::error(
                "tool_search needs a 'query' — describe what you need to do (e.g. 'send a telegram message').".to_string(),
            ));
        }

        let Some(registry) = self.registry.upgrade() else {
            tracing::error!(
                "tool_search: its registry is gone, so nothing can be discovered or activated"
            );
            return Ok(ToolResult::error(
                "Tool discovery is unavailable: the tool registry is no longer live. This is a                  bug, not a missing tool — do not conclude the tool you searched for does not                  exist."
                    .to_string(),
            ));
        };

        let matches = registry.search_tools(query, MAX_RESULTS);
        if matches.is_empty() {
            return Ok(ToolResult::success(format!(
                "No additional tools matched \"{query}\". Your core tools may already cover it; \
                 otherwise try different words or a category (browser, channels, agents, media, \
                 system, utility)."
            )));
        }

        let matches: Vec<_> = if context.is_guest() {
            matches
                .into_iter()
                .filter(|(name, ..)| super::scope::guest_allows(name))
                .collect()
        } else {
            matches
        };
        if matches.is_empty() {
            return Ok(ToolResult::success(format!(
                "Nothing outside your current tools matches \"{query}\" on this turn. A guest \
                 turn is scoped to: {}. Answer with those.",
                super::scope::GUEST_ALLOWED_TOOLS.join(", ")
            )));
        }

        let names: std::collections::HashSet<String> =
            matches.iter().map(|(n, ..)| n.clone()).collect();

        registry.activate_tools(context.session_id, names.iter().cloned());
        let defs = registry.definitions_for(&names);

        let mut out = format!(
            "Found {} tool(s) — call the one you need directly (params below); it activates on use:\n\n",
            defs.len()
        );
        for def in &defs {
            out.push_str(&format!(
                "### {} [{}]\n{}\nschema: {}\n\n",
                def.name,
                super::catalog::tool_category(&def.name),
                def.description,
                serde_json::to_string(&def.input_schema).unwrap_or_default(),
            ));
        }
        if let Some(hints) = crate::hints::hints_for(query).await {
            out.push_str(&hints);
        }
        Ok(ToolResult::success(out))
    }
}
