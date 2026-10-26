//! Progressive tool disclosure.
//!
//! Every model tool is sent on every API call, so a large catalogue is paid for on every
//! turn even when the model never uses most of it. Tool search replaces the deferrable tools
//! in the model-visible array with three bridge tools:
//!
//! - `tool_search` — find tools by name or description,
//! - `tool_describe` — read one tool's full schema,
//! - `tool_call` — run a discovered tool.
//!
//! The catalogue is rebuilt from the live tool specs on every assembly. A catalogue cached per
//! session drifts from the registry and silently drops tools, so nothing here is cached.

use std::collections::BTreeSet;

use phoenix_core::tool::{RiskLevel, ToolSpec};
use serde_json::{Value, json};

/// How the tool search bridge is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolSearchMode {
    /// Every tool stays directly visible. The bridge tools are not advertised.
    #[default]
    Off,
    /// The deferrable tools are always replaced by the bridge.
    On,
    /// The bridge replaces the deferrable tools only when the catalogue is large enough to
    /// be worth hiding.
    Auto,
}

impl ToolSearchMode {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "off" | "false" | "disabled" => ToolSearchMode::Off,
            "on" | "true" | "always" => ToolSearchMode::On,
            "auto" => ToolSearchMode::Auto,
            _ => return None,
        })
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ToolSearchMode::Off => "off",
            ToolSearchMode::On => "on",
            ToolSearchMode::Auto => "auto",
        }
    }
}

/// The tool search configuration.
#[derive(Debug, Clone)]
pub struct ToolSearchConfig {
    pub mode: ToolSearchMode,
    /// In `auto` mode, the bridge is used once the catalogue exceeds this many tools.
    pub threshold: usize,
    /// The default number of results `tool_search` returns.
    pub search_default_limit: usize,
    /// The hard cap on `tool_search` results.
    pub max_search_limit: usize,
    /// The tools that may be deferred. An empty set means "every tool that is not core".
    pub defer: BTreeSet<String>,
}

impl Default for ToolSearchConfig {
    fn default() -> Self {
        Self {
            mode: ToolSearchMode::Off,
            threshold: 24,
            search_default_limit: 8,
            max_search_limit: 50,
            defer: BTreeSet::new(),
        }
    }
}

impl ToolSearchConfig {
    /// The tools that are never deferred, whatever the configuration says.
    ///
    /// A turn that cannot read a file, change a file or publish a plan is not a coding turn,
    /// so the handful of tools that carry that capability always stay visible.
    pub fn is_core(&self, name: &str) -> bool {
        NEVER_DEFERRED.contains(&name)
    }

    /// Whether a tool may be deferred.
    pub fn is_deferrable(&self, name: &str) -> bool {
        if self.is_core(name) {
            return false;
        }
        if self.defer.is_empty() {
            return true;
        }
        self.defer.contains(name)
    }
}

/// The tools that always stay directly visible.
pub const NEVER_DEFERRED: &[&str] = &[
    "fs_read",
    "fs_list_dir",
    "fs_write",
    "apply_patch",
    "skill",
    "update_plan",
    TOOL_SEARCH_NAME,
    TOOL_DESCRIBE_NAME,
    TOOL_CALL_NAME,
];

/// The bridge tool that lists candidate tools.
pub const TOOL_SEARCH_NAME: &str = "tool_search";
/// The bridge tool that returns one tool's full schema.
pub const TOOL_DESCRIBE_NAME: &str = "tool_describe";
/// The bridge tool that runs a discovered tool.
pub const TOOL_CALL_NAME: &str = "tool_call";

/// Which tools the model sees and which ones it must discover first.
#[derive(Debug, Clone, Default)]
pub struct ToolSearchPlan {
    /// The tools the model may call directly.
    pub visible: Vec<ToolSpec>,
    /// The tools that were withheld and are reachable through the bridge.
    pub deferred: Vec<ToolSpec>,
}

impl ToolSearchPlan {
    /// Whether the bridge is in effect.
    pub fn is_active(&self) -> bool {
        !self.deferred.is_empty()
    }
}

/// The spec of the `tool_search` bridge tool.
pub fn tool_search_spec() -> ToolSpec {
    ToolSpec::new(
        TOOL_SEARCH_NAME,
        "Search the tool catalogue for tools that can do what you need. Returns the names and one-line descriptions of matching tools. Use `tool_describe` for a tool's full arguments, then `tool_call` to run it.",
        json!({
            "type": "object",
            "properties": {
                "query": {"type": "string", "description": "What you want to do, e.g. 'search the code' or 'create a file'"},
                "limit": {"type": "integer", "description": "Maximum tools to return"}
            },
            "required": ["query"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(5_000)
    .with_max_output_bytes(16 * 1024)
    .with_categories(&["meta"])
    .with_idempotent(true)
}

/// The spec of the `tool_describe` bridge tool.
pub fn tool_describe_spec() -> ToolSpec {
    ToolSpec::new(
        TOOL_DESCRIBE_NAME,
        "Return the full description and argument schema of one tool from the catalogue.",
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "The tool's name"}
            },
            "required": ["name"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(5_000)
    .with_max_output_bytes(16 * 1024)
    .with_categories(&["meta"])
    .with_idempotent(true)
}

/// The spec of the `tool_call` bridge tool.
pub fn tool_call_spec() -> ToolSpec {
    ToolSpec::new(
        TOOL_CALL_NAME,
        "Run a tool that you discovered with `tool_search`. Pass the tool's name and the arguments it expects, exactly as described by `tool_describe`.",
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "The tool's name"},
                "arguments": {"type": "object", "description": "The arguments for the tool, matching its schema"}
            },
            "required": ["name"],
            "additionalProperties": false
        }),
        RiskLevel::ReadOnly,
    )
    .with_timeout_ms(60_000)
    .with_max_output_bytes(256 * 1024)
    .with_categories(&["meta"])
}

/// The three bridge tool specs.
pub fn bridge_specs() -> Vec<ToolSpec> {
    vec![tool_search_spec(), tool_describe_spec(), tool_call_spec()]
}

/// Decide which tools the model sees.
///
/// `specs` is the live catalogue. The result never invents a tool: a deferred tool is still
/// in the registry and still reachable through `tool_call`.
pub fn plan(specs: &[ToolSpec], config: &ToolSearchConfig) -> ToolSearchPlan {
    if config.mode == ToolSearchMode::Off {
        return ToolSearchPlan {
            visible: specs.to_vec(),
            deferred: Vec::new(),
        };
    }
    if config.mode == ToolSearchMode::Auto && specs.len() < config.threshold {
        return ToolSearchPlan {
            visible: specs.to_vec(),
            deferred: Vec::new(),
        };
    }
    let mut visible = Vec::with_capacity(specs.len());
    let mut deferred = Vec::new();
    for spec in specs {
        if config.is_deferrable(&spec.name) {
            deferred.push(spec.clone());
        } else {
            visible.push(spec.clone());
        }
    }
    if deferred.is_empty() {
        return ToolSearchPlan {
            visible: specs.to_vec(),
            deferred: Vec::new(),
        };
    }
    visible.extend(bridge_specs());
    ToolSearchPlan { visible, deferred }
}

/// Find the tools that match a search query.
///
/// The ranking is deliberately simple and explainable: an exact name match wins, then a name
/// that contains the query, then a description that contains it. Ties keep the catalogue's
/// own order, so the result is stable.
pub fn search(specs: &[ToolSpec], query: &str, limit: usize) -> Vec<ToolSpec> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut exact = Vec::new();
    let mut in_name = Vec::new();
    let mut in_description = Vec::new();
    for spec in specs {
        let name = spec.name.to_lowercase();
        if name == needle {
            exact.push(spec.clone());
        } else if name.contains(&needle) {
            in_name.push(spec.clone());
        } else if spec.description.to_lowercase().contains(&needle) {
            in_description.push(spec.clone());
        }
    }
    let mut results = exact;
    results.append(&mut in_name);
    results.append(&mut in_description);
    results.truncate(limit);
    results
}

/// The catalogue entry for one tool, rendered for the model.
pub fn describe(spec: &ToolSpec) -> Value {
    json!({
        "name": spec.name,
        "description": spec.description,
        "parameters": spec.input_schema,
        "risk": spec.risk.as_str(),
        "idempotent": spec.idempotent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str, description: &str) -> ToolSpec {
        ToolSpec::new(
            name,
            description,
            json!({"type": "object"}),
            RiskLevel::ReadOnly,
        )
    }

    fn catalogue() -> Vec<ToolSpec> {
        vec![
            spec("fs_read", "Read a file"),
            spec("fs_write", "Write a file"),
            spec("web_search", "Search the web for news"),
            spec("browser_navigate", "Open a URL in the browser"),
        ]
    }

    #[test]
    fn off_keeps_every_tool_visible() {
        let plan = plan(&catalogue(), &ToolSearchConfig::default());
        assert_eq!(plan.visible.len(), 4);
        assert!(plan.deferred.is_empty());
        assert!(!plan.is_active());
    }

    #[test]
    fn on_defers_the_non_core_tools_and_adds_the_bridge() {
        let config = ToolSearchConfig {
            mode: ToolSearchMode::On,
            ..Default::default()
        };
        let plan = plan(&catalogue(), &config);
        assert!(plan.is_active());
        assert!(plan.visible.iter().any(|spec| spec.name == "fs_read"));
        assert!(plan.visible.iter().any(|spec| spec.name == "fs_write"));
        assert!(
            plan.visible
                .iter()
                .any(|spec| spec.name == TOOL_SEARCH_NAME)
        );
        assert!(
            plan.visible
                .iter()
                .any(|spec| spec.name == TOOL_DESCRIBE_NAME)
        );
        assert!(plan.visible.iter().any(|spec| spec.name == TOOL_CALL_NAME));
        assert!(plan.deferred.iter().any(|spec| spec.name == "web_search"));
        assert!(
            plan.deferred
                .iter()
                .any(|spec| spec.name == "browser_navigate")
        );
    }

    #[test]
    fn auto_keeps_a_small_catalogue_visible() {
        let config = ToolSearchConfig {
            mode: ToolSearchMode::Auto,
            threshold: 24,
            ..Default::default()
        };
        let plan = plan(&catalogue(), &config);
        assert!(plan.deferred.is_empty());
    }

    #[test]
    fn auto_defers_a_large_catalogue() {
        let config = ToolSearchConfig {
            mode: ToolSearchMode::Auto,
            threshold: 2,
            ..Default::default()
        };
        let plan = plan(&catalogue(), &config);
        assert!(plan.is_active());
    }

    #[test]
    fn an_explicit_defer_list_is_honoured() {
        let config = ToolSearchConfig {
            mode: ToolSearchMode::On,
            defer: ["web_search".to_string()].into_iter().collect(),
            ..Default::default()
        };
        let plan = plan(&catalogue(), &config);
        assert!(plan.deferred.iter().any(|spec| spec.name == "web_search"));
        // A tool that is not on the list stays visible.
        assert!(
            plan.visible
                .iter()
                .any(|spec| spec.name == "browser_navigate")
        );
    }

    #[test]
    fn search_ranks_an_exact_name_first() {
        let results = search(&catalogue(), "web_search", 10);
        assert_eq!(results[0].name, "web_search");
    }

    #[test]
    fn search_matches_a_description() {
        let results = search(&catalogue(), "browser", 10);
        assert_eq!(results[0].name, "browser_navigate");
    }

    #[test]
    fn search_respects_the_limit() {
        let results = search(&catalogue(), "file", 1);
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn an_empty_query_matches_nothing() {
        assert!(search(&catalogue(), "   ", 10).is_empty());
    }

    #[test]
    fn describe_carries_the_schema() {
        let described = describe(&catalogue()[0]);
        assert_eq!(described["name"], "fs_read");
        assert_eq!(described["parameters"]["type"], "object");
    }
}
