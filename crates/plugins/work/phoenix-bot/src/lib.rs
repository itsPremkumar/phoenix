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
            "Create, inspect, edit, pause/resume, archive, or delete specialist bots, get or set a bot's model configuration, check fleet health, or read a bot's inbox and event history.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "get", "create", "update", "pause", "resume", "archive", "delete", "events", "health", "capabilities", "inbox", "model_get", "model_set", "model_clear"]
                    },
                    "bot_id": { "type": "string" },
                    "name": { "type": "string" },
                    "role": { "type": "string" },
                    "display_name": { "type": "string" },
                    "soul": { "type": "string" },
                    "model": { "type": "string" },
                    "provider": { "type": "string" },
                    "params": { "type": "object" },
                    "department": { "type": "string" },
                    "capabilities": { "type": "array", "items": { "type": "string" } },
                    "toolsets": { "type": "array", "items": { "type": "string" } },
                    "skills": { "type": "array", "items": { "type": "string" } },
                    "reason": { "type": "string" },
                    "state": { "type": "string" },
                    "limit": { "type": "integer", "default": 25 }
                },
                "required": ["action"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 8192;
        spec.categories = vec!["bots".into(), "fleet".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments["action"].as_str().unwrap_or("list");
        let limit = arguments["limit"].as_u64().unwrap_or(25) as usize;
        let actor = arguments["actor"]
            .as_str()
            .unwrap_or("agent")
            .to_string();
        // Pull a string array the agent may have sent as a list or a comma
        // separated string.
        fn str_list(value: &Value) -> Vec<String> {
            match value {
                Value::Array(items) => items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect(),
                Value::String(text) => text
                    .split(',')
                    .map(|part| part.trim().to_string())
                    .filter(|part| !part.is_empty())
                    .collect(),
                _ => Vec::new(),
            }
        }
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
            "create" => {
                let Some(name) = arguments["name"].as_str() else {
                    return ToolOutput::error("name is required for create action");
                };
                let Some(role) = arguments["role"].as_str() else {
                    return ToolOutput::error("role is required for create action");
                };
                let request = NewBot {
                    name: name.trim().to_string(),
                    role: role.trim().to_string(),
                    display_name: arguments["display_name"].as_str().map(str::to_string),
                    soul: arguments["soul"].as_str().map(str::to_string),
                    model: arguments["model"].as_str().map(str::to_string),
                    department: arguments["department"].as_str().map(str::to_string),
                    capabilities: str_list(&arguments["capabilities"]),
                    toolsets: str_list(&arguments["toolsets"]),
                    skills: str_list(&arguments["skills"]),
                    max_concurrency: 1,
                    actor: actor.clone(),
                    ..Default::default()
                };
                if let Err(err) = request.validate() {
                    return ToolOutput::error(format!("Invalid bot request: {err}"));
                }
                match self.service.create_bot(request).await {
                    Ok(bot) => ToolOutput::ok(format!(
                        "Created bot '{}' (role '{}') with id '{}'",
                        bot.name, bot.role, bot.id
                    ))
                    .with_structured(serde_json::to_value(bot).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to create bot: {err}")),
                }
            }
            "update" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for update action");
                };
                let patch = BotPatch {
                    display_name: arguments["display_name"].as_str().map(str::to_string),
                    role: arguments["role"].as_str().map(str::to_string),
                    soul: arguments["soul"].as_str().map(str::to_string),
                    model: arguments["model"].as_str().map(str::to_string),
                    department: arguments["department"].as_str().map(str::to_string),
                    capabilities: arguments
                        .get("capabilities")
                        .filter(|value| !value.is_null())
                        .map(|value| str_list(value)),
                    toolsets: arguments
                        .get("toolsets")
                        .filter(|value| !value.is_null())
                        .map(|value| str_list(value)),
                    skills: arguments
                        .get("skills")
                        .filter(|value| !value.is_null())
                        .map(|value| str_list(value)),
                    ..Default::default()
                };
                match self.service.patch_bot(bot_id, patch, &actor).await {
                    Ok(bot) => ToolOutput::ok(format!("Updated bot '{}'", bot.name))
                        .with_structured(serde_json::to_value(bot).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to update bot: {err}")),
                }
            }
            "pause" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for pause action");
                };
                let reason = arguments["reason"].as_str().unwrap_or("paused by agent");
                match self.service.pause_bot(bot_id, reason, &actor).await {
                    Ok(bot) => ToolOutput::ok(format!("Paused bot '{}'", bot.name))
                        .with_structured(serde_json::to_value(bot).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to pause bot: {err}")),
                }
            }
            "resume" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for resume action");
                };
                match self.service.resume_bot(bot_id, &actor).await {
                    Ok(bot) => ToolOutput::ok(format!("Resumed bot '{}'", bot.name))
                        .with_structured(serde_json::to_value(bot).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to resume bot: {err}")),
                }
            }
            "archive" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for archive action");
                };
                let reason = arguments["reason"].as_str().unwrap_or("archived by agent");
                match self.service.archive_bot(bot_id, reason, &actor).await {
                    Ok(bot) => ToolOutput::ok(format!("Archived bot '{}'", bot.name))
                        .with_structured(serde_json::to_value(bot).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to archive bot: {err}")),
                }
            }
            "delete" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for delete action");
                };
                match self.service.delete_bot(bot_id, &actor).await {
                    Ok(true) => ToolOutput::ok(format!("Deleted bot '{bot_id}'")),
                    Ok(false) => ToolOutput::error(format!("Bot '{bot_id}' not found")),
                    Err(err) => ToolOutput::error(format!("Failed to delete bot: {err}")),
                }
            }
            "events" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for events action");
                };
                match self.service.list_events(bot_id, limit).await {
                    Ok(events) => ToolOutput::ok(format!(
                        "Found {} events for bot '{bot_id}'",
                        events.len()
                    ))
                    .with_structured(json!({ "bot_id": bot_id, "events": events })),
                    Err(err) => ToolOutput::error(format!("Failed to list bot events: {err}")),
                }
            }
            "health" => match self.service.get_health_overview().await {
                Ok(health) => ToolOutput::ok("Bot fleet health overview")
                    .with_structured(serde_json::to_value(health).unwrap_or_default()),
                Err(err) => ToolOutput::error(format!("Failed to get fleet health: {err}")),
            },
            "model_get" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for model_get action");
                };
                match self.service.get_model_config(bot_id).await {
                    Ok(Some(config)) => ToolOutput::ok(format!(
                        "Model config for '{bot_id}': {}",
                        config.model
                    ))
                    .with_structured(serde_json::to_value(config).unwrap_or_default()),
                    Ok(None) => ToolOutput::ok(format!(
                        "Bot '{bot_id}' has no operator model override and runs its role default"
                    )),
                    Err(err) => ToolOutput::error(format!("Failed to get model config: {err}")),
                }
            }
            "model_set" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for model_set action");
                };
                let Some(model) = arguments["model"].as_str() else {
                    return ToolOutput::error("model is required for model_set action");
                };
                let config = BotModelConfig {
                    bot_name: bot_id.to_string(),
                    model: model.trim().to_string(),
                    provider: arguments["provider"].as_str().map(str::to_string),
                    params: arguments.get("params").cloned().unwrap_or(Value::Null),
                };
                match self.service.set_model_config(config).await {
                    Ok(saved) => ToolOutput::ok(format!(
                        "Set model config for '{bot_id}' to {}",
                        saved.model
                    ))
                    .with_structured(serde_json::to_value(saved).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to set model config: {err}")),
                }
            }
            "model_clear" => {
                let Some(bot_id) = arguments["bot_id"].as_str() else {
                    return ToolOutput::error("bot_id is required for model_clear action");
                };
                match self.service.clear_model_config(bot_id).await {
                    Ok(true) => ToolOutput::ok(format!(
                        "Cleared the operator model override for '{bot_id}'"
                    )),
                    Ok(false) => ToolOutput::ok(format!(
                        "Bot '{bot_id}' had no operator model override"
                    )),
                    Err(err) => ToolOutput::error(format!("Failed to clear model config: {err}")),
                }
            }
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
