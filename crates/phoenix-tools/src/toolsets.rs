//! Toolset registry.
//!
//! A toolset is a named group of tools. Toolsets may include other toolsets, so a group can
//! be built from smaller ones. Resolution is recursive with cycle detection, which turns a
//! configuration mistake into a reported error instead of a hang.
//!
//! The registry decides *which* tools the model may see. It does not decide whether a tool
//! may *run* — that is the tool policy's job, and a tool may legitimately be visible while
//! its calls are denied.

use std::collections::{BTreeMap, BTreeSet};

/// A named group of tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolset {
    pub name: String,
    pub description: String,
    /// Tool names this toolset contributes directly.
    pub tools: Vec<String>,
    /// Other toolsets this one includes. Their tools are added to this set.
    pub includes: Vec<String>,
}

impl Toolset {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        tools: &[&str],
        includes: &[&str],
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            tools: tools.iter().map(|tool| tool.to_string()).collect(),
            includes: includes.iter().map(|name| name.to_string()).collect(),
        }
    }
}

/// A toolset that could not be resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolsetError {
    /// The named toolset does not exist.
    Unknown(String),
    /// The toolset graph contains a cycle.
    Cycle(Vec<String>),
}

impl std::fmt::Display for ToolsetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ToolsetError::Unknown(name) => write!(f, "unknown toolset `{name}`"),
            ToolsetError::Cycle(path) => {
                write!(f, "toolset cycle: {}", path.join(" -> "))
            }
        }
    }
}

impl std::error::Error for ToolsetError {}

/// The set of toolsets and the operator's choice of which ones are active.
#[derive(Debug, Clone)]
pub struct ToolsetRegistry {
    toolsets: BTreeMap<String, Toolset>,
    /// The active toolsets. `None` means "every registered toolset is active".
    enabled: Option<BTreeSet<String>>,
    /// Toolsets that are inactive even when `enabled` is `None`.
    disabled: BTreeSet<String>,
}

impl Default for ToolsetRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolsetRegistry {
    /// Build a registry holding the built-in toolset catalogue.
    pub fn new() -> Self {
        let mut registry = Self {
            toolsets: BTreeMap::new(),
            enabled: None,
            disabled: BTreeSet::new(),
        };
        for toolset in builtin_toolsets() {
            registry.register(toolset);
        }
        registry
    }

    /// Build a registry with no built-in toolsets.
    pub fn empty() -> Self {
        Self {
            toolsets: BTreeMap::new(),
            enabled: None,
            disabled: BTreeSet::new(),
        }
    }

    /// Add a toolset, replacing any toolset with the same name.
    pub fn register(&mut self, toolset: Toolset) {
        self.toolsets.insert(toolset.name.clone(), toolset);
    }

    /// Restrict the registry to the named toolsets. `None` restores "all toolsets active".
    pub fn set_enabled(&mut self, enabled: Option<Vec<String>>) {
        self.enabled = enabled.map(|names| names.into_iter().collect());
    }

    /// Deactivate a toolset by name.
    pub fn disable(&mut self, name: impl Into<String>) {
        self.disabled.insert(name.into());
    }

    /// The names of every registered toolset.
    pub fn names(&self) -> Vec<String> {
        self.toolsets.keys().cloned().collect()
    }

    /// The description of one toolset, if it exists.
    pub fn description(&self, name: &str) -> Option<&str> {
        self.toolsets
            .get(name)
            .map(|toolset| toolset.description.as_str())
    }

    /// Whether a toolset is active under the current selection.
    pub fn is_enabled(&self, name: &str) -> bool {
        if self.disabled.contains(name) {
            return false;
        }
        match &self.enabled {
            Some(enabled) => enabled.contains(name),
            None => true,
        }
    }

    /// Resolve one toolset into the set of tool names it contributes.
    ///
    /// The result includes the tools of every included toolset, transitively. A cycle is an
    /// error, not a hang.
    pub fn resolve(&self, name: &str) -> Result<BTreeSet<String>, ToolsetError> {
        let mut resolved = BTreeSet::new();
        let mut path = Vec::new();
        self.resolve_into(name, &mut resolved, &mut path)?;
        Ok(resolved)
    }

    /// Resolve every active toolset into the union of their tool names.
    pub fn resolve_active(&self) -> Result<BTreeSet<String>, ToolsetError> {
        let mut all = BTreeSet::new();
        for name in self.toolsets.keys() {
            if !self.is_enabled(name) {
                continue;
            }
            all.extend(self.resolve(name)?);
        }
        Ok(all)
    }

    /// The active toolsets and the tools each contributes. Used by the API and the CLI to
    /// explain what the model can see and why.
    pub fn active_summary(&self) -> Result<Vec<(String, Vec<String>)>, ToolsetError> {
        let mut summary = Vec::new();
        for name in self.toolsets.keys() {
            if !self.is_enabled(name) {
                continue;
            }
            summary.push((name.clone(), self.resolve(name)?.into_iter().collect()));
        }
        Ok(summary)
    }

    fn resolve_into(
        &self,
        name: &str,
        resolved: &mut BTreeSet<String>,
        path: &mut Vec<String>,
    ) -> Result<(), ToolsetError> {
        let Some(toolset) = self.toolsets.get(name) else {
            return Err(ToolsetError::Unknown(name.to_string()));
        };
        if let Some(start) = path.iter().position(|entry| entry == name) {
            let mut cycle = path[start..].to_vec();
            cycle.push(name.to_string());
            return Err(ToolsetError::Cycle(cycle));
        }
        path.push(name.to_string());
        for tool in &toolset.tools {
            resolved.insert(tool.clone());
        }
        for included in &toolset.includes {
            self.resolve_into(included, resolved, path)?;
        }
        path.pop();
        Ok(())
    }
}

/// The built-in toolset catalogue.
///
/// The names mirror the capability groups an operator thinks in, not the implementation
/// modules. A tool may appear in several groups; the groups are views, not partitions.
pub fn builtin_toolsets() -> Vec<Toolset> {
    vec![
        Toolset::new(
            "core",
            "The minimum a coding turn needs: read, write, patch and plan.",
            &[
                "fs_read",
                "fs_list_dir",
                "fs_write",
                "apply_patch",
                "update_plan",
            ],
            &[],
        ),
        Toolset::new(
            "filesystem",
            "Inspect and change files under the workspace roots.",
            &[
                "fs_read",
                "fs_list_dir",
                "fs_find",
                "fs_grep",
                "view_image",
                "fs_write",
                "apply_patch",
            ],
            &[],
        ),
        Toolset::new(
            "read",
            "Read-only inspection of the workspace.",
            &[
                "fs_read",
                "fs_list_dir",
                "fs_find",
                "fs_grep",
                "fs_stat",
                "fs_checksum",
                "text_base64",
                "text_hash",
                "text_json_query",
                "text_regex",
                "time_now",
                "uuid_generate",
                "url_inspect",
                "view_image",
                "skill",
            ],
            &[],
        ),
        Toolset::new(
            "write",
            "Mutating the workspace: full file writes, patch application and path verbs.",
            &[
                "fs_write",
                "apply_patch",
                "fs_mkdir",
                "fs_copy",
                "fs_move",
                "fs_delete",
            ],
            &[],
        ),
        Toolset::new(
            "shell",
            "Allowlisted process execution and managed interactive sessions.",
            &[
                "shell_exec",
                "exec_command",
                "write_stdin",
                "request_permissions",
            ],
            &[],
        ),
        Toolset::new(
            "memory",
            "Durable workspace memory.",
            &["memory_read", "memory_write"],
            &[],
        ),
        Toolset::new(
            "skills",
            "Discover and manage the skill library.",
            &["skill", "skill_manage"],
            &[],
        ),
        Toolset::new(
            "web",
            "Network-facing tools. Each one is separately opt-in.",
            &[
                "web_search",
                "web_extract",
                "web_crawl",
                "web_archive",
                "web_sources",
                "web_browse",
                "image_generate",
                "deep_research",
                "browser_navigate",
                "browser_click",
                "browser_type",
                "browser_extract",
                "browser_screenshot",
                "browser_history",
                "browser_close",
            ],
            &[],
        ),
        Toolset::new(
            "research",
            "Evidence gathering and synthesis over the network.",
            &["web_search", "deep_research"],
            &[],
        ),
        Toolset::new(
            "planning",
            "Publish the plan the agent is following.",
            &["update_plan"],
            &[],
        ),
        Toolset::new(
            "code",
            "Call the tools from a JavaScript program instead of one call at a time.",
            &[crate::code_mode::CODE_MODE_TOOL],
            &[],
        ),
        Toolset::new(
            "orchestration",
            "Delegate to specialists and exchange messages with them.",
            &[
                "delegate_to_bot",
                "transfer_to_bot",
                "spawn_subagent_to_bot",
                "list_subagents",
                "collect_subagent",
                "report_progress",
                "message_agent",
                "agent_inbox",
                "acknowledge_agent_message",
                "propose_bot_profile",
            ],
            &[],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_a_flat_toolset() {
        let registry = ToolsetRegistry::new();
        let tools = registry.resolve("core").unwrap();
        assert!(tools.contains("fs_read"));
        assert!(tools.contains("apply_patch"));
        assert!(!tools.contains("shell_exec"));
    }

    #[test]
    fn resolves_includes_transitively() {
        let mut registry = ToolsetRegistry::new();
        registry.register(Toolset::new(
            "everything",
            "all of it",
            &["todo_list"],
            &["core", "web"],
        ));
        let tools = registry.resolve("everything").unwrap();
        assert!(tools.contains("fs_read"));
        assert!(tools.contains("web_search"));
        assert!(tools.contains("todo_list"));
    }

    #[test]
    fn a_cycle_is_reported_not_hung() {
        let mut registry = ToolsetRegistry::empty();
        registry.register(Toolset::new("a", "a", &[], &["b"]));
        registry.register(Toolset::new("b", "b", &[], &["a"]));
        let error = registry.resolve("a").unwrap_err();
        assert!(matches!(error, ToolsetError::Cycle(_)));
        assert!(error.to_string().contains("cycle"));
    }

    #[test]
    fn an_unknown_include_is_reported() {
        let mut registry = ToolsetRegistry::empty();
        registry.register(Toolset::new("a", "a", &[], &["nope"]));
        let error = registry.resolve("a").unwrap_err();
        assert_eq!(error, ToolsetError::Unknown("nope".to_string()));
    }

    #[test]
    fn an_enabled_selection_narrows_the_active_set() {
        let mut registry = ToolsetRegistry::new();
        registry.set_enabled(Some(vec!["read".to_string()]));
        let active = registry.resolve_active().unwrap();
        assert!(active.contains("fs_read"));
        assert!(!active.contains("fs_write"));
    }

    #[test]
    fn a_disabled_toolset_stays_disabled_inside_a_selection() {
        let mut registry = ToolsetRegistry::new();
        registry.set_enabled(Some(vec!["core".to_string(), "web".to_string()]));
        registry.disable("web");
        let active = registry.resolve_active().unwrap();
        assert!(active.contains("fs_read"));
        assert!(!active.contains("web_search"));
    }

    #[test]
    fn every_builtin_toolset_resolves() {
        let registry = ToolsetRegistry::new();
        for name in registry.names() {
            registry.resolve(&name).unwrap_or_else(|error| {
                panic!("builtin toolset `{name}` does not resolve: {error}")
            });
        }
    }

    #[test]
    fn the_active_summary_reports_the_resolved_tools() {
        let registry = ToolsetRegistry::new();
        let summary = registry.active_summary().unwrap();
        let core = summary.iter().find(|(name, _)| name == "core").unwrap();
        assert!(core.1.iter().any(|tool| tool == "fs_read"));
    }
}
