//! Phoenix Workforce Plugin (`phoenix.workforce.core`).
#![allow(unused_imports, dead_code)]
//!
//! Provides agent workforce rosters, specialist councils, and emergency war rooms.

pub mod bots;
pub mod councils;
pub mod roster;
pub mod router;
pub mod war_room;

pub use phoenix_bot as bot_plugin;
pub use phoenix_bot::{BotProfile as FullBotProfile, BotService, PhoenixBotPlugin};

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::{PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest};
use serde_json::{json, Value};
use std::sync::Arc;

pub use bots::{BotProfile, KillSwitchState};
pub use councils::{CouncilCase, CouncilRegistry};
pub use roster::{WorkerSpec, WorkforceRoster};
pub use router::{create_router, WorkforceApiState};
pub use war_room::WarRoomSession;

pub struct WorkforcePlugin {
    roster: Arc<WorkforceRoster>,
}

impl Default for WorkforcePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkforcePlugin {
    pub const ID: &'static str = "phoenix.workforce.core";
    pub const SERVICE: &'static str = "phoenix.workforce.roster";

    pub fn new() -> Self {
        Self {
            roster: Arc::new(WorkforceRoster::new()),
        }
    }

    pub fn roster(&self) -> Arc<WorkforceRoster> {
        self.roster.clone()
    }
}

struct WorkforceRosterTool {
    roster: Arc<WorkforceRoster>,
}

#[async_trait]
impl PhoenixTool for WorkforceRosterTool {
    fn plugin_id(&self) -> &str {
        WorkforcePlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "workforce_roster_query",
            "Query or register active specialist workers on the Phoenix Workforce Roster.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "get"]
                    },
                    "worker_id": { "type": "string" }
                },
                "required": ["action"]
            }),
            RiskLevel::ReadOnly,
        );
        spec.timeout_ms = 5_000;
        spec.max_output_bytes = 4096;
        spec.categories = vec!["workforce".into(), "agents".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments["action"].as_str().unwrap_or("list");
        match action {
            "list" => {
                let workers = self.roster.list();
                ToolOutput::ok(format!("Found {} workforce workers", workers.len()))
                    .with_structured(json!({ "workers": workers }))
            }
            "get" => {
                let Some(worker_id) = arguments["worker_id"].as_str() else {
                    return ToolOutput::error("worker_id is required for get action");
                };
                match self.roster.get(worker_id) {
                    Some(w) => ToolOutput::ok(format!("Worker '{}'", w.name))
                        .with_structured(serde_json::to_value(w).unwrap_or_default()),
                    None => ToolOutput::error(format!("Worker '{worker_id}' not found")),
                }
            }
            other => ToolOutput::error(format!("Unsupported workforce action: {other}")),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for WorkforcePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("agents", "workforce"));
        manifest.capabilities.extend([
            "workforce.roster".into(),
            "workforce.war_room".into(),
            "workforce.councils".into(),
        ]);
        manifest.requested_permissions.extend([
            "agents.workforce".into(),
            "tools.register".into(),
            "services.register".into(),
            "routes.register".into(),
        ]);
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let _ = context.register_service(Self::SERVICE, self.roster.clone());
        let _ = context.register_tool(Arc::new(WorkforceRosterTool {
            roster: self.roster.clone(),
        }));
        // The roster's HTTP surface is plugin-owned and shares this plugin's own roster; the
        // API host mounts the contribution behind its shared transport policy.
        if let Err(error) = context.register_route(
            format!("/api/plugins/{}/v1", Self::ID),
            crate::create_router(self.roster.clone()),
        ) {
            tracing::warn!(plugin = Self::ID, %error, "the workforce route surface was not mounted");
        }
        tracing::info!(plugin = Self::ID, "workforce plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "workforce plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
