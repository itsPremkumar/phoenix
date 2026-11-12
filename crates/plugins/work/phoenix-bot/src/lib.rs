//! Phoenix Bot Plugin (`phoenix.bot.core`).
//!
//! Provides specialist bot profiles, capabilities resolution, fleet health,
//! autonomous routines, and agent-to-agent inbox management.

pub mod api;
pub mod domain;
pub mod forge;
pub mod modes;
pub mod presets;
pub mod runtime;
pub mod scope;
pub mod services;
pub mod storage;
pub mod ticket_worker;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugins::{PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest};
use serde_json::{json, Value};
use std::sync::Arc;

pub use api::create_bot_router;
pub use domain::*;
pub use forge::*;
pub use presets::*;
pub use runtime::{allowed_skills, allowed_subagents, plan_for, BotFocus, BotPreset, BotSpecialization};
pub use scope::{BotMemoryScope, BotSkillBinding, BotToolBinding, ResolvedBotModel};
pub use services::BotService;
pub use storage::{
    bot_json, event_json, BotDirectory, BotDirectoryPlugin, BotProfileRepository, SurrealBotStore,
};

/// The bot a durable row describes.
///
/// A row is the storage provider's shape; a profile is the bot's. The mapper
/// is public so a host that already holds a row does not have to read it
/// again to ask the bot crate what it means.
pub fn profile_from_row(row: &phoenix_storage_surrealdb::BotRow) -> crate::domain::BotProfile {
    crate::storage::SurrealBotStore::to_domain_bot(row.clone())
}

pub struct PhoenixBotPlugin {
    service: Arc<BotService>,
}

impl PhoenixBotPlugin {
    pub const ID: &'static str = "phoenix.bot.core";
    pub const SERVICE: &'static str = "phoenix.bot.service";

    pub fn new(service: Arc<BotService>) -> Self {
        Self { service }
    }

    pub fn service(&self) -> Arc<BotService> {
        self.service.clone()
    }
}

struct BotFleetTool {
    service: Arc<BotService>,
}

#[async_trait]
impl PhoenixTool for BotFleetTool {
    fn plugin_id(&self) -> &str {
        PhoenixBotPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "bot_fleet_manage",
            "List specialist bots, inspect bot capabilities, check fleet health, or read a bot's inbox.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "get", "health", "capabilities", "inbox"]
                    },
                    "bot_id": { "type": "string" },
                    "state": { "type": "string" },
                    "department": { "type": "string" },
                    "limit": { "type": "integer", "default": 25 }
                },
                "required": ["action"]
            }),
            RiskLevel::ReadOnly,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 8192;
        spec.categories = vec!["bots".into(), "fleet".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments["action"].as_str().unwrap_or("list");
        let limit = arguments["limit"].as_u64().unwrap_or(25) as usize;
        match action {
            "list" => {
                let state = arguments["state"].as_str();
                let department = arguments["department"].as_str();
                match self.service.list_bots(state, department, limit).await {
                    Ok(bots) => ToolOutput::ok(format!("Found {} specialist bots", bots.len()))
                        .with_structured(json!({ "bots": bots })),
                    Err(err) => ToolOutput::error(format!("Failed to list bots: {err}")),
                }
            }
            "get" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for get action");
                };
                match self.service.get_bot(bot_id).await {
                    Ok(Some(bot)) => ToolOutput::ok(format!("Bot '{}'", bot.name))
                        .with_structured(serde_json::to_value(bot).unwrap_or_default()),
                    Ok(None) => ToolOutput::error(format!("Bot '{bot_id}' not found")),
                    Err(err) => ToolOutput::error(format!("Failed to fetch bot: {err}")),
                }
            }
            "health" => match self.service.get_health_overview().await {
                Ok(health) => ToolOutput::ok("Bot fleet health overview")
                    .with_structured(serde_json::to_value(health).unwrap_or_default()),
                Err(err) => ToolOutput::error(format!("Failed to get fleet health: {err}")),
            },
            "capabilities" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for capabilities action");
                };
                match self.service.get_capabilities(bot_id).await {
                    Ok(caps) => ToolOutput::ok(format!("Capabilities for '{bot_id}'"))
                        .with_structured(serde_json::to_value(caps).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to get capabilities: {err}")),
                }
            }
            "inbox" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for inbox action");
                };
                match self.service.get_inbox(bot_id, false, limit).await {
                    Ok(inbox) => ToolOutput::ok(format!("Inbox for '{bot_id}'"))
                        .with_structured(serde_json::to_value(inbox).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to get inbox: {err}")),
                }
            }
            other => ToolOutput::error(format!("Unsupported bot action: {other}")),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for PhoenixBotPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("agents", "bot"));
        manifest.capabilities.extend([
            "bot.profile".into(),
            "bot.capabilities".into(),
            "bot.performance".into(),
            "bot.inbox".into(),
            "bot.routines".into(),
            "bot.health".into(),
            "bot.kill_switch".into(),
            "bot.audit".into(),
        ]);
        manifest.requested_permissions.extend([
            "agents.bot".into(),
            "tools.register".into(),
            "services.register".into(),
            "routes.register".into(),
        ]);
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // Every registration is checked. A failed tool registration used to be
        // discarded, which left the plugin healthy with a missing tool and
        // nothing to say so.
        context
            .register_service(Self::SERVICE, self.service.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(BotFleetTool {
                service: self.service.clone(),
            }))
            .map_err(|error| error.to_string())?;
        // The bot fleet's HTTP surface is plugin-owned and required; a host that cannot mount
        // it fails this activation instead of hiding the surface.
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::create_bot_router(self.service.clone()),
            )
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "phoenix bot plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "phoenix bot plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        // The health check looks at the fleet. A plugin that always answers
        // "yes" tells the operator nothing.
        match self.service.get_health_overview().await {
            Ok(overview) => {
                if overview.kill_switch {
                    return Err("the bot fleet kill switch is engaged".into());
                }
                Ok(())
            }
            Err(error) => Err(format!("the bot fleet cannot be read: {error}")),
        }
    }
}
