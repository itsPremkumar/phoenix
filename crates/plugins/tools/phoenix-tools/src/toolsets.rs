use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolset {
    pub name: String,
    pub description: String,
    pub tools: Vec<String>,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolsetError {
    Unknown(String),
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

/// One toolset resolved against the tools a concrete registry actually
/// registered. Declared tools that the composition did not register are kept
/// apart so a listing never advertises a tool that cannot be called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolsetAvailability {
    pub name: String,
    pub description: String,
    /// Whether the toolset selection configuration enables the toolset.
    pub selected: bool,
    /// Declared tools that are registered and callable.
    pub tools: Vec<String>,
    /// Declared tools that the composition did not register.
    pub unavailable: Vec<String>,
    /// Set when the toolset could not be resolved (a cycle or an unknown
    /// include); the tool lists are empty in that case.
    pub error: Option<String>,
}

impl ToolsetAvailability {
    /// Whether the toolset contributes at least one callable tool.
    pub fn available(&self) -> bool {
        !self.tools.is_empty()
    }

    /// Whether the toolset is selected and contributes callable tools.
    pub fn enabled(&self) -> bool {
        self.selected && self.available()
    }

    /// Why the toolset is not fully usable, or `None` when it is selected and
    /// every declared tool is registered.
    pub fn reason(&self) -> Option<&str> {
        if let Some(error) = self.error.as_deref() {
            return Some(error);
        }
        if !self.selected {
            return Some("not selected");
        }
        if self.tools.is_empty() {
            return Some(
                "none of its tools are registered in this composition; they are disabled by policy or configuration",
            );
        }
        if !self.unavailable.is_empty() {
            return Some(
                "some of its tools are not registered in this composition; they are disabled by policy or configuration",
            );
        }
        None
    }
}

#[derive(Debug, Clone)]
pub struct ToolsetRegistry {
    toolsets: BTreeMap<String, Toolset>,
    enabled: Option<BTreeSet<String>>,
    disabled: BTreeSet<String>,
}

impl Default for ToolsetRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolsetRegistry {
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

    pub fn empty() -> Self {
        Self {
            toolsets: BTreeMap::new(),
            enabled: None,
            disabled: BTreeSet::new(),
        }
    }

    pub fn register(&mut self, toolset: Toolset) {
        self.toolsets.insert(toolset.name.clone(), toolset);
    }

    pub fn set_enabled(&mut self, enabled: Option<Vec<String>>) {
        self.enabled = enabled.map(|names| names.into_iter().collect());
    }

    pub fn disable(&mut self, name: impl Into<String>) {
        self.disabled.insert(name.into());
    }

    pub fn names(&self) -> Vec<String> {
        self.toolsets.keys().cloned().collect()
    }

    pub fn description(&self, name: &str) -> Option<&str> {
        self.toolsets
            .get(name)
            .map(|toolset| toolset.description.as_str())
    }

    pub fn is_enabled(&self, name: &str) -> bool {
        if self.disabled.contains(name) {
            return false;
        }
        match &self.enabled {
            Some(enabled) => enabled.contains(name),
            None => true,
        }
    }

    pub fn resolve(&self, name: &str) -> Result<BTreeSet<String>, ToolsetError> {
        let mut resolved = BTreeSet::new();
        let mut path = Vec::new();
        self.resolve_into(name, &mut resolved, &mut path)?;
        Ok(resolved)
    }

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

    /// Resolve every toolset against the tools a concrete registry
    /// registered. Tools the composition gated off (by policy or by
    /// configuration) are reported as unavailable instead of being advertised.
    pub fn availability(&self, registered: &BTreeSet<String>) -> Vec<ToolsetAvailability> {
        self.toolsets
            .keys()
            .map(|name| {
                let description = self.description(name).unwrap_or_default().to_string();
                let selected = self.is_enabled(name);
                match self.resolve(name) {
                    Ok(resolved) => {
                        let (tools, unavailable): (Vec<String>, Vec<String>) = resolved
                            .into_iter()
                            .partition(|tool| registered.contains(tool));
                        ToolsetAvailability {
                            name: name.clone(),
                            description,
                            selected,
                            tools,
                            unavailable,
                            error: None,
                        }
                    }
                    Err(error) => ToolsetAvailability {
                        name: name.clone(),
                        description,
                        selected,
                        tools: Vec::new(),
                        unavailable: Vec::new(),
                        error: Some(error.to_string()),
                    },
                }
            })
            .collect()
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
            &code_mode_tool_names(),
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
    fn availability_omits_tools_the_registry_never_registered() {
        let mut registry = ToolsetRegistry::empty();
        registry.register(Toolset::new(
            "shell",
            "process execution",
            &["shell_exec", "exec_command"],
            &[],
        ));
        let registered = BTreeSet::from(["exec_command".to_string()]);
        let entries = registry.availability(&registered);
        let shell = entries
            .iter()
            .find(|entry| entry.name == "shell")
            .expect("the shell toolset is listed");
        assert!(shell.selected);
        assert!(shell.available());
        assert!(shell.enabled());
        assert_eq!(shell.tools, vec!["exec_command".to_string()]);
        assert_eq!(shell.unavailable, vec!["shell_exec".to_string()]);
        assert!(shell
            .reason()
            .is_some_and(|reason| reason.contains("not registered")));
    }

    #[test]
    fn a_toolset_with_no_registered_tools_is_not_enabled() {
        let registry = ToolsetRegistry::new();
        let registered = BTreeSet::from(["fs_read".to_string()]);
        let entries = registry.availability(&registered);
        let shell = entries
            .iter()
            .find(|entry| entry.name == "shell")
            .expect("the shell toolset is listed");
        assert!(shell.selected);
        assert!(!shell.available());
        assert!(!shell.enabled());
        assert!(shell.tools.is_empty());
        assert!(shell.unavailable.iter().any(|tool| tool == "shell_exec"));
        assert!(shell
            .reason()
            .is_some_and(|reason| reason.contains("policy or configuration")));
    }

    #[test]
    fn a_cycle_is_reported_in_availability_instead_of_blanking_the_listing() {
        let mut registry = ToolsetRegistry::empty();
        registry.register(Toolset::new("a", "a", &[], &["b"]));
        registry.register(Toolset::new("b", "b", &[], &["a"]));
        let entries = registry.availability(&BTreeSet::new());
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|entry| entry
            .error
            .as_deref()
            .is_some_and(|error| error.contains("cycle"))));
    }
}

// The `code` toolset lists the Code Mode tool; with the code-mode feature
// disabled the list is empty and the toolset registers nothing.
#[cfg(feature = "code-mode")]
fn code_mode_tool_names() -> &'static [&'static str] {
    &[crate::code_mode::CODE_MODE_TOOL]
}
#[cfg(not(feature = "code-mode"))]
fn code_mode_tool_names() -> &'static [&'static str] {
    &[]
}
