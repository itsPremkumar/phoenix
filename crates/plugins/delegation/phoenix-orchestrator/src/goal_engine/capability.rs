use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use phoenix_config::Config;
use phoenix_storage_surrealdb::BotRepository;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleCapacity {
    pub role: String,
    pub active_bots: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelEntry {
    pub name: String,
    pub provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityManifest {
    pub tools: Vec<String>,
    pub toolsets: Vec<String>,
    pub models: Vec<ModelEntry>,
    pub roles: Vec<String>,
    pub role_capacity: Vec<RoleCapacity>,
    pub max_task_concurrency: usize,
    pub subagents_enabled: bool,
    pub guardian_enabled: bool,
    pub collaboration: String,
    pub delegation_depth: u8,
    pub deep_research_enabled: bool,
    pub web_tools_enabled: bool,
    pub filesystem_tools_enabled: bool,
    pub memory_enabled: bool,
    pub letta_enabled: bool,
    pub storage_engine: String,
    pub autonomy_mode: String,
    pub auto_staff: bool,
    pub max_bots_per_goal: usize,
}

impl CapabilityManifest {
    pub fn collect(
        config: &Config,
        tool_names: Vec<String>,
        toolsets: Vec<String>,
        bots: &[phoenix_storage_surrealdb::workforce::BotRow],
    ) -> Self {
        let web_markers = ["web_search", "web_extract", "deep_research"];
        let web_tools_enabled = tool_names
            .iter()
            .any(|name| web_markers.contains(&name.as_str()));
        let filesystem_markers = ["fs_read", "fs_list_dir", "fs_write", "apply_patch"];
        let filesystem_tools_enabled = tool_names
            .iter()
            .any(|name| filesystem_markers.contains(&name.as_str()));

        let mut role_counts: BTreeMap<String, usize> = BTreeMap::new();
        for bot in bots {
            if bot.state == "active" {
                *role_counts.entry(bot.role.clone()).or_default() += 1;
            }
        }
        let mut role_capacity: Vec<RoleCapacity> = role_counts
            .into_iter()
            .map(|(role, active_bots)| RoleCapacity { role, active_bots })
            .collect();
        for role in [
            "general",
            "researcher",
            "planner",
            "architect",
            "coder",
            "reviewer",
            "tester",
        ] {
            if !role_capacity.iter().any(|entry| entry.role == role) {
                role_capacity.push(RoleCapacity {
                    role: role.to_string(),
                    active_bots: 0,
                });
            }
        }
        role_capacity.sort_by(|a, b| a.role.cmp(&b.role));

        let mut entries: Vec<ModelEntry> = config
            .models
            .iter()
            .map(|model| ModelEntry {
                name: model.id.clone(),
                provider: model.provider.clone(),
                context_window: model.context_window.map(u64::from),
            })
            .collect();
        if entries.is_empty() {
            if let Some(default_model) = config.default_model.clone() {
                entries.push(ModelEntry {
                    name: default_model,
                    provider: "default".to_string(),
                    context_window: None,
                });
            }
        }

        Self {
            tools: tool_names,
            toolsets,
            models: entries,
            roles: [
                "general",
                "researcher",
                "planner",
                "architect",
                "coder",
                "reviewer",
                "tester",
            ]
            .iter()
            .map(|role| role.to_string())
            .collect(),
            role_capacity,
            max_task_concurrency: config.orchestrator.max_concurrency,
            subagents_enabled: config.orchestrator.enable_subagents,
            guardian_enabled: config.orchestrator.guardian,
            collaboration: config.orchestrator.collaboration.clone(),
            delegation_depth: config.orchestrator.max_delegation_depth,
            deep_research_enabled: config.tools.deep_research,
            web_tools_enabled,
            filesystem_tools_enabled,
            memory_enabled: true,
            letta_enabled: config.letta.enabled,
            storage_engine: match config.database.engine {
                phoenix_config::DatabaseEngine::Sqlite => "sqlite".to_string(),
                phoenix_config::DatabaseEngine::Surreal => "surreal".to_string(),
            },
            autonomy_mode: config.autonomy.mode.clone(),
            auto_staff: config.autonomy.auto_staff,
            max_bots_per_goal: config.autonomy.max_bots_per_goal,
        }
    }

    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({"error": "manifest not serializable"}))
    }

    pub fn to_prompt_section(&self) -> String {
        let tools = if self.tools.is_empty() {
            "(none)".to_string()
        } else {
            self.tools.join(", ")
        };
        let models = if self.models.is_empty() {
            "(none configured)".to_string()
        } else {
            self.models
                .iter()
                .map(|model| match model.context_window {
                    Some(window) => format!("{} ({}, ctx {})", model.name, model.provider, window),
                    None => format!("{} ({})", model.name, model.provider),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let workforce = self
            .role_capacity
            .iter()
            .map(|entry| format!("{}: {}", entry.role, entry.active_bots))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "System capability snapshot (authoritative; plan strictly within it):\n\
             - Available tools: {tools}\n\
             - Models: {models}\n\
             - Task roles (the only allowed role values): {}\n\
             - Active workforce by role: {workforce}\n\
             - Task execution capacity: {} concurrent tasks, subagents {}, guardian review {}\n\
             - Deep research engine: {}; live web tools: {}; workspace filesystem tools: {}\n\
             - Staffing budget: at most {} new bots per goal\n\
             Do not plan around tools, models or roles that are not listed here.",
            self.roles.join(", "),
            self.max_task_concurrency,
            if self.subagents_enabled { "on" } else { "off" },
            if self.guardian_enabled { "on" } else { "off" },
            if self.deep_research_enabled {
                "on"
            } else {
                "off"
            },
            if self.web_tools_enabled {
                "available"
            } else {
                "absent"
            },
            if self.filesystem_tools_enabled {
                "available"
            } else {
                "absent"
            },
            self.max_bots_per_goal,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_section_lists_capacity() {
        let manifest = CapabilityManifest {
            tools: vec!["web_search".into(), "fs_read".into()],
            toolsets: vec![],
            models: vec![ModelEntry {
                name: "test-model".into(),
                provider: "openai_compatible".into(),
                context_window: Some(128_000),
            }],
            roles: vec!["coder".into()],
            role_capacity: vec![RoleCapacity {
                role: "coder".into(),
                active_bots: 2,
            }],
            max_task_concurrency: 4,
            subagents_enabled: true,
            guardian_enabled: false,
            collaboration: "single".into(),
            delegation_depth: 2,
            deep_research_enabled: true,
            web_tools_enabled: true,
            filesystem_tools_enabled: true,
            memory_enabled: true,
            letta_enabled: false,
            storage_engine: "sqlite".into(),
            autonomy_mode: "supervised".into(),
            auto_staff: true,
            max_bots_per_goal: 8,
        };
        let text = manifest.to_prompt_section();
        assert!(text.contains("web_search"));
        assert!(text.contains("test-model (openai_compatible, ctx 128000)"));
        assert!(text.contains("4 concurrent tasks"));
        assert!(text.contains("at most 8 new bots per goal"));
        let json = manifest.to_json();
        assert_eq!(json["max_task_concurrency"], json!(4));
    }
}
