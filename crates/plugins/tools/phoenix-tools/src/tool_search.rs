use std::collections::BTreeSet;

use phoenix_core::tool::{RiskLevel, ToolCapability, ToolSpec};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolSearchMode {
    #[default]
    Off,
    On,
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

#[derive(Debug, Clone)]
pub struct ToolSearchConfig {
    pub mode: ToolSearchMode,
    pub threshold: usize,
    pub search_default_limit: usize,
    pub max_search_limit: usize,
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
    pub fn is_core(&self, name: &str) -> bool {
        NEVER_DEFERRED.contains(&name)
    }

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

pub const TOOL_SEARCH_NAME: &str = "tool_search";
pub const TOOL_DESCRIBE_NAME: &str = "tool_describe";
pub const TOOL_CALL_NAME: &str = "tool_call";

#[derive(Debug, Clone, Default)]
pub struct ToolSearchPlan {
    pub visible: Vec<ToolSpec>,
    pub deferred: Vec<ToolSpec>,
}

impl ToolSearchPlan {
    pub fn is_active(&self) -> bool {
        !self.deferred.is_empty()
    }
}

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
    .with_capabilities(&[ToolCapability::tool_search()])
    .with_idempotent(true)
}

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

pub fn bridge_specs() -> Vec<ToolSpec> {
    vec![tool_search_spec(), tool_describe_spec(), tool_call_spec()]
}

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

fn query_tokens(value: &str) -> Vec<String> {
    value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_ascii_lowercase())
        .collect()
}

pub fn search(specs: &[ToolSpec], query: &str, limit: usize) -> Vec<ToolSpec> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let tokens = query_tokens(&needle);
    let mut scored: Vec<(i32, usize, ToolSpec)> = Vec::new();
    for (index, spec) in specs.iter().enumerate() {
        let name = spec.name.to_ascii_lowercase();
        let description = spec.description.to_ascii_lowercase();
        let mut score = 0;
        if name == needle {
            score += 1000;
        } else if name.contains(&needle) {
            score += 500;
        }
        if description.contains(&needle) {
            score += 200;
        }
        // Token overlap lets natural phrasing ("web search") resolve a
        // snake_case tool name (web_search) and description words.
        if !tokens.is_empty() {
            let name_tokens = query_tokens(&name);
            let description_tokens = query_tokens(&description);
            let name_hits = tokens
                .iter()
                .filter(|token| name_tokens.iter().any(|name_token| name_token == *token))
                .count();
            let description_hits = tokens
                .iter()
                .filter(|token| description_tokens.iter().any(|word| word == *token))
                .count();
            if name_hits == tokens.len() {
                score += 400;
            } else if name_hits > 0 {
                score += 100 * name_hits as i32;
            }
            if description_hits > 0 {
                score += 20 * description_hits as i32;
            }
        }
        if score > 0 {
            scored.push((score, index, spec.clone()));
        }
    }
    scored.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    scored
        .into_iter()
        .map(|(_, _, spec)| spec)
        .take(limit)
        .collect()
}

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
        assert!(plan
            .visible
            .iter()
            .any(|spec| spec.name == TOOL_SEARCH_NAME));
        assert!(plan
            .visible
            .iter()
            .any(|spec| spec.name == TOOL_DESCRIBE_NAME));
        assert!(plan.visible.iter().any(|spec| spec.name == TOOL_CALL_NAME));
        assert!(plan.deferred.iter().any(|spec| spec.name == "web_search"));
        assert!(plan
            .deferred
            .iter()
            .any(|spec| spec.name == "browser_navigate"));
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
    fn natural_phrasing_finds_a_snake_case_tool() {
        let results = search(&catalogue(), "web search", 4);
        assert_eq!(
            results.first().map(|spec| spec.name.as_str()),
            Some("web_search")
        );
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
        assert!(plan
            .visible
            .iter()
            .any(|spec| spec.name == "browser_navigate"));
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
