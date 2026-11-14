//! Phoenix Kanban Plugin (`phoenix.kanban.core`).
//!
//! Provides task board management, card lifecycle, and progress tracking
//! as an independent, enterprise-grade plugin crate.

pub mod api;
pub mod domain;
pub mod kanban;
pub mod services;
pub mod storage;

pub use api::create_kanban_router;
pub use domain::*;
pub use kanban::*;
pub use services::*;
pub use storage::*;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct KanbanPlugin {
    manifest: PluginManifest,
    service: Option<Arc<KanbanService>>,
}

impl KanbanPlugin {
    pub const ID: &'static str = "phoenix.kanban.core";
    pub const SERVICE: &'static str = "phoenix.kanban.service";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "workflow"));
        manifest.capabilities.extend([
            "kanban.board".into(),
            "kanban.card.create".into(),
            "kanban.card.move".into(),
            "kanban.card.update".into(),
            "kanban.card.list".into(),
            "kanban.card.delete".into(),
            "kanban.events".into(),
            "kanban.sync".into(),
        ]);
        manifest.requested_permissions.extend([
            "tools.register".into(),
            "services.register".into(),
            "routes.register".into(),
        ]);

        Self {
            manifest,
            service: None,
        }
    }

    pub fn with_service(mut self, service: Arc<KanbanService>) -> Self {
        self.service = Some(service);
        self
    }
}

impl Default for KanbanPlugin {
    fn default() -> Self {
        Self::new()
    }
}

struct KanbanServiceTool {
    service: Arc<KanbanService>,
}

#[async_trait]
impl PhoenixTool for KanbanServiceTool {
    fn plugin_id(&self) -> &str {
        KanbanPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "kanban_board_manage",
            "List, create, move, or update cards on the Phoenix Kanban board.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "create", "move", "update", "delete", "metrics"]
                    },
                    "board_id": { "type": "string", "default": "default" },
                    "card_id": { "type": "string" },
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "status": {
                        "type": "string",
                        "enum": ["backlog", "ready", "in_progress", "blocked", "approval", "review", "done"]
                    },
                    "priority": {
                        "type": "string",
                        "enum": ["low", "medium", "high", "urgent"]
                    },
                    "assignee": { "type": "string" },
                    "note": { "type": "string" }
                },
                "required": ["action"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 8192;
        spec.categories = vec!["kanban".into(), "workflow".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments["action"].as_str().unwrap_or("list");
        let board_id = arguments["board_id"].as_str().unwrap_or("default");
        match action {
            "list" => {
                let status = arguments["status"].as_str();
                let assignee = arguments["assignee"].as_str();
                match self.service.list_cards(board_id, status, assignee).await {
                    Ok(cards) => {
                        ToolOutput::ok(format!("Found {} cards on board '{board_id}'", cards.len()))
                            .with_structured(json!({ "board_id": board_id, "cards": cards }))
                    }
                    Err(err) => ToolOutput::error(format!("Failed to list cards: {err}")),
                }
            }
            "metrics" => match self.service.get_metrics(board_id).await {
                Ok(metrics) => ToolOutput::ok("Kanban board metrics")
                    .with_structured(serde_json::to_value(metrics).unwrap_or_default()),
                Err(err) => ToolOutput::error(format!("Failed to get metrics: {err}")),
            },
            "create" => {
                let Some(title) = arguments["title"].as_str() else {
                    return ToolOutput::error("title is required for create action");
                };
                let description = arguments["description"].as_str().map(String::from);
                let status = arguments["status"]
                    .as_str()
                    .map(CardStatus::parse)
                    .or(Some(CardStatus::Ready));
                let priority = arguments["priority"].as_str().map(CardPriority::parse);
                let assignee = arguments["assignee"].as_str().map(String::from);
                match self
                    .service
                    .create_card(
                        board_id,
                        title,
                        description,
                        status,
                        assignee,
                        priority,
                        "agent",
                    )
                    .await
                {
                    Ok(card) => ToolOutput::ok(format!(
                        "Created Kanban card '{}' ({})",
                        card.title, card.id
                    ))
                    .with_structured(serde_json::to_value(card).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to create card: {err}")),
                }
            }
            "move" => {
                let Some(card_id) = arguments["card_id"].as_str() else {
                    return ToolOutput::error("card_id is required for move action");
                };
                let Some(status_str) = arguments["status"].as_str() else {
                    return ToolOutput::error("status is required for move action");
                };
                let new_status = CardStatus::parse(status_str);
                let note = arguments["note"].as_str().map(String::from);
                match self
                    .service
                    .move_card(board_id, card_id, new_status, note, "agent")
                    .await
                {
                    Ok(card) => {
                        ToolOutput::ok(format!("Moved card '{}' to {}", card.id, card.status))
                            .with_structured(serde_json::to_value(card).unwrap_or_default())
                    }
                    Err(err) => ToolOutput::error(format!("Failed to move card: {err}")),
                }
            }
            "update" => {
                let Some(card_id) = arguments["card_id"].as_str() else {
                    return ToolOutput::error("card_id is required for update action");
                };
                let mut patch = CardPatch::default();
                if let Some(title) = arguments["title"].as_str() {
                    patch.title = Some(title.to_string());
                }
                if let Some(description) = arguments["description"].as_str() {
                    patch.description = Some(description.to_string());
                }
                if let Some(status) = arguments["status"].as_str() {
                    patch.status = Some(CardStatus::parse(status));
                }
                if let Some(priority) = arguments["priority"].as_str() {
                    patch.priority = Some(CardPriority::parse(priority));
                }
                if let Some(assignee) = arguments["assignee"].as_str() {
                    patch.assignee = Some(Some(assignee.to_string()));
                }
                if let Some(note) = arguments["note"].as_str() {
                    patch.evidence = Some(note.to_string());
                }
                match self
                    .service
                    .update_card(board_id, card_id, patch, "agent")
                    .await
                {
                    Ok(card) => ToolOutput::ok(format!("Updated Kanban card '{}'", card.id))
                        .with_structured(serde_json::to_value(card).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to update card: {err}")),
                }
            }
            "delete" => {
                let Some(card_id) = arguments["card_id"].as_str() else {
                    return ToolOutput::error("card_id is required for delete action");
                };
                match self.service.delete_card(card_id, "agent").await {
                    Ok(()) => ToolOutput::ok(format!("Deleted Kanban card '{card_id}'")),
                    Err(err) => ToolOutput::error(format!("Failed to delete card: {err}")),
                }
            }
            other => ToolOutput::error(format!("Unsupported kanban action: {other}")),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for KanbanPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        if let Some(service) = &self.service {
            let _ = context.register_service(Self::SERVICE, Arc::clone(service));
            let _ = context.register_tool(Arc::new(KanbanServiceTool {
                service: Arc::clone(service),
            }));
            // The board's HTTP surface is plugin-owned and required: the API host mounts this
            // contribution behind its shared auth and request-bounds policy, and a host that
            // cannot mount it fails this activation instead of reporting a surfaceless board.
            context
                .register_required_route(
                    format!("/api/plugins/{}/v1", Self::ID),
                    crate::create_kanban_router(Arc::clone(service)),
                )
                .map_err(|error| error.to_string())?;
        }
        tracing::info!(plugin = Self::ID, "Kanban plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Kanban plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
