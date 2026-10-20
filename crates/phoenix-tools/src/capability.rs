//! The `capability` tool: the agent's view of what this Phoenix contains.
//!
//! The tool answers three questions — *what is here*, *what is in one registry*, and *is
//! it healthy* — from the registries that already exist. A registry that could not be read
//! reports `count: null`, never `0`: an unreadable registry is not an empty one.

use serde_json::{json, Value};

/// The health of one registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Ok,
    Degraded,
    Unavailable,
}

impl Health {
    /// The stable wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Health::Ok => "ok",
            Health::Degraded => "degraded",
            Health::Unavailable => "unavailable",
        }
    }
}

/// One registry.
#[derive(Debug, Clone)]
pub struct Registry {
    /// The registry's name.
    pub name: &'static str,
    /// What the registry holds.
    pub kind: &'static str,
    /// The number of entries, or `None` when the registry could not be read.
    pub count: Option<usize>,
    /// The health of the registry.
    pub health: Health,
    /// A short description of what was found.
    pub detail: String,
}

impl Registry {
    /// The JSON shape of a registry.
    pub fn to_json(&self) -> Value {
        json!({
            "registry": self.name,
            "kind": self.kind,
            "count": self.count,
            "health": self.health.as_str(),
            "detail": self.detail,
        })
    }
}

/// Build a registry entry from a count that may not be readable.
fn counted(name: &'static str, kind: &'static str, count: Option<usize>, noun: &str) -> Registry {
    let health = match count {
        Some(0) => Health::Degraded,
        Some(_) => Health::Ok,
        None => Health::Unavailable,
    };
    let detail = match count {
        Some(count) => format!("{count} {noun}"),
        None => format!("the {name} registry could not be read"),
    };
    Registry {
        name,
        kind,
        count,
        health,
        detail,
    }
}

impl crate::ToolRegistry {
    /// The registries this registry can read.
    ///
    /// The list is what the tool can see from where it runs. A registry that is not in
    /// reach is reported as unavailable rather than quietly left out.
    pub async fn capability_registries(&self) -> Vec<Registry> {
        let mut registries = Vec::new();

        let tools = self.specs().len();
        registries.push(counted("tools", "capability", Some(tools), "tool(s) are offered"));

        let skill_dirs = phoenix_skills::default_skill_dirs(
            self.jail
                .as_ref()
                .and_then(|jail| jail.roots().first())
                .map(|root| root.as_path()),
        );
        let skills = phoenix_skills::discover_skills(&skill_dirs).len();
        registries.push(counted(
            "skills",
            "capability",
            Some(skills),
            "skill(s) are installed",
        ));

        let servers = self
            .mcp_servers
            .iter()
            .filter(|server| server.enabled)
            .count();
        registries.push(counted(
            "mcp",
            "extension",
            Some(servers),
            "MCP server(s) are enabled",
        ));

        let plugins = self.plugins.len();
        registries.push(counted(
            "wiring",
            "extension",
            Some(plugins),
            "plugin tool(s) are mounted",
        ));

        // The model router is present or it is not: the configured model *list* is not
        // reachable from here, so the count is reported as unreadable rather than guessed.
        registries.push(Registry {
            name: "models",
            kind: "capability",
            count: self.models.as_ref().map(|_| 1),
            health: if self.models.is_some() {
                Health::Ok
            } else {
                Health::Unavailable
            },
            detail: if self.models.is_some() {
                "a model router is configured".to_string()
            } else {
                "the model registry could not be read".to_string()
            },
        });

        match &self.store {
            Some(store) => {
                match store.list_bots(None, None, 500).await {
                    Ok(bots) => registries.push(counted(
                        "bots",
                        "workforce",
                        Some(bots.len()),
                        "bot(s) are registered",
                    )),
                    Err(_) => registries.push(counted(
                        "bots",
                        "workforce",
                        None,
                        "bot(s) are registered",
                    )),
                }
                match store.list_capability_records(None).await {
                    Ok(records) => registries.push(counted(
                        "capabilities",
                        "workforce",
                        Some(records.len()),
                        "capability record(s) are stored",
                    )),
                    Err(_) => registries.push(counted(
                        "capabilities",
                        "workforce",
                        None,
                        "capability record(s) are stored",
                    )),
                }
                match store.search_memory_terms(&[], None, 500).await {
                    Ok(memories) => registries.push(counted(
                        "memory",
                        "memory",
                        Some(memories.len()),
                        "memory record(s) are stored",
                    )),
                    Err(_) => registries.push(counted(
                        "memory",
                        "memory",
                        None,
                        "memory record(s) are stored",
                    )),
                }
            }
            None => {
                registries.push(counted("bots", "workforce", None, "bot(s) are registered"));
                registries.push(counted(
                    "capabilities",
                    "workforce",
                    None,
                    "capability record(s) are stored",
                ));
                registries.push(counted(
                    "memory",
                    "memory",
                    None,
                    "memory record(s) are stored",
                ));
            }
        }

        registries
    }
}

/// The catalog entry for the capability tool.
pub fn capability_spec() -> crate::ToolSpec {
    crate::ToolSpec::new(
        "capability",
        "Report what this Phoenix contains: the tools, the skills, the MCP servers, the models, the bots, the capabilities, the mounted plugins and the stored memory. Use `list` for every registry, `describe` for one, and `health` for the state of each. A registry that could not be read reports a null count, never zero.",
        json!({"type":"object","properties":{"action":{"type":"string","enum":["list","describe","health"]},"registry":{"type":"string","description":"The registry to describe, for example `tools` or `memory`"}},"required":["action"],"additionalProperties":false}),
        crate::RiskLevel::ReadOnly,
    )
    .with_timeout_ms(10_000)
    .with_max_output_bytes(16 * 1024)
    .with_categories(&["introspection"])
}
