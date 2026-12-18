#![forbid(unsafe_code)]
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

// Additive characterization of the two card stores' policy differences.
// The file lives under `services/`; the path attribute keeps this declaration
// in the crate root without touching `services/mod.rs`.
#[path = "services/policy_hooks.rs"]
pub mod policy_hooks;
pub use policy_hooks::{
    dependency_blocks, dependency_satisfied, event_kind, wip_allows, DependencyGateSets,
    EventKindAdapter, StorePolicyHooks,
};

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
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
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
                        "enum": ["list", "create", "move", "update", "delete", "metrics", "work_start", "work_stop", "time_log", "deps_set", "wip_get", "wip_set", "recurring_set", "recurring_list", "recurring_instantiate"]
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
                    "note": { "type": "string" },
                    "who": { "type": "string" },
                    "seconds": { "type": "integer" },
                    "dependencies": { "type": "array", "items": { "type": "string" } },
                    "limits": {
                        "type": "object",
                        "description": "column name -> WIP limit for wip_set",
                        "additionalProperties": { "type": "integer" }
                    }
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
        let actor = "agent";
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
            "work_start" => {
                let Some(card_id) = arguments["card_id"].as_str() else {
                    return ToolOutput::error("card_id is required for work_start action");
                };
                let who = arguments["who"].as_str().unwrap_or("agent");
                match self.service.start_work(board_id, card_id, who).await {
                    Ok(card) => ToolOutput::ok(format!(
                        "Work started on '{}' (total {}s logged so far)",
                        card.title, card.time_spent_seconds
                    )),
                    Err(err) => ToolOutput::error(format!("Failed to start work: {err}")),
                }
            }
            "work_stop" => {
                let Some(card_id) = arguments["card_id"].as_str() else {
                    return ToolOutput::error("card_id is required for work_stop action");
                };
                match self.service.stop_work(board_id, card_id).await {
                    Ok(card) => ToolOutput::ok(format!(
                        "Work stopped on '{}': {} logged in total",
                        card.title,
                        humantime_word(card.time_spent_seconds)
                    )),
                    Err(err) => ToolOutput::error(format!("Failed to stop work: {err}")),
                }
            }
            "time_log" => {
                let Some(card_id) = arguments["card_id"].as_str() else {
                    return ToolOutput::error("card_id is required for time_log action");
                };
                let Some(seconds) = arguments["seconds"].as_u64() else {
                    return ToolOutput::error("seconds is required for time_log action");
                };
                if seconds == 0 {
                    return ToolOutput::error("seconds must be at least 1");
                }
                let who = arguments["who"].as_str().unwrap_or("agent");
                let note = arguments["note"].as_str().map(str::to_string);
                match self
                    .service
                    .log_time(board_id, card_id, who, seconds, note)
                    .await
                {
                    Ok(card) => ToolOutput::ok(format!(
                        "Logged {} on '{}': {} logged in total",
                        humantime_word(seconds),
                        card.title,
                        humantime_word(card.time_spent_seconds)
                    )),
                    Err(err) => ToolOutput::error(format!("Failed to log time: {err}")),
                }
            }
            "deps_set" => {
                let Some(card_id) = arguments["card_id"].as_str() else {
                    return ToolOutput::error("card_id is required for deps_set action");
                };
                let dependencies: Vec<String> = match arguments.get("dependencies") {
                    Some(Value::Array(items)) => items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect(),
                    _ => Vec::new(),
                };
                match self
                    .service
                    .set_dependencies(board_id, card_id, dependencies, "agent")
                    .await
                {
                    Ok(card) => ToolOutput::ok(format!(
                        "Dependencies of '{}' set: {}",
                        card.title,
                        if card.dependencies.is_empty() { "none".to_string() } else { card.dependencies.join(", ") }
                    )),
                    Err(err) => ToolOutput::error(format!("Failed to set dependencies: {err}")),
                }
            }
            "wip_get" => match self.service.wip_limits(board_id).await {
                Ok(limits) => {
                    if limits.is_empty() {
                        ToolOutput::ok(format!("Board '{board_id}' has no WIP limits"))
                    } else {
                        ToolOutput::ok(format!("WIP limits for board '{board_id}'"))
                            .with_structured(json!({ "limits": limits }))
                    }
                }
                Err(err) => ToolOutput::error(format!("Failed to read WIP limits: {err}")),
            },
            "recurring_set" => {
                let Some(title) = arguments["title"].as_str() else {
                    return ToolOutput::error("title is required for recurring_set");
                };
                let trigger = arguments.get("trigger").cloned().unwrap_or(json!({"every_seconds": 86400}));
                let def = crate::domain::RecurringCardDef {
                    id: format!("rec-{}", uuid::Uuid::new_v4()),
                    board_id: board_id.to_string(),
                    title: title.trim().to_string(),
                    description: arguments["description"].as_str().map(str::to_string),
                    status: arguments["status"].as_str().unwrap_or("todo").to_string(),
                    priority: arguments["priority"].as_str().map(str::to_string),
                    assignee: arguments["assignee"].as_str().map(str::to_string),
                    trigger,
                    last_instantiated: None,
                    created_by: actor.to_string(),
                };
                let mut defs = match self.service.recurring_definitions(board_id).await {
                    Ok(defs) => defs,
                    // A failed read is never an empty board: writing back a list
                    // built from it would delete every existing definition.
                    Err(err) => {
                        return ToolOutput::error(format!("Failed to read recurring cards: {err}"))
                    }
                };
                if defs.len() >= 100 {
                    return ToolOutput::error(format!(
                        "Board '{board_id}' already holds the maximum of 100 recurring card definitions"
                    ));
                }
                defs.push(def.clone());
                match self
                    .service
                    .set_recurring_definitions(board_id, defs, actor)
                    .await
                {
                    Ok(_) => ToolOutput::ok(format!(
                        "Recurring card '{}' set on board '{board_id}'",
                        def.title
                    ))
                    .with_structured(json!({ "definition": def })),
                    Err(err) => {
                        ToolOutput::error(format!("Failed to set recurring card: {err}"))
                    }
                }
            }
            "recurring_list" => {
                match self.service.recurring_definitions(board_id).await {
                    Ok(defs) => {
                        let now = chrono::Utc::now();
                        let rows: Vec<Value> = defs
                            .iter()
                            .map(|def| {
                                let (due, reason) =
                                    crate::services::KanbanService::recurring_is_due(def, now);
                                let mut value =
                                    serde_json::to_value(def).unwrap_or(Value::Null);
                                value["due"] = json!(due);
                                value["due_reason"] = json!(reason);
                                value
                            })
                            .collect();
                        ToolOutput::ok(format!(
                            "Found {} recurring card definition(s) on board '{board_id}'",
                            rows.len()
                        ))
                        .with_structured(json!({ "recurring": rows }))
                    }
                    Err(err) => {
                        ToolOutput::error(format!("Failed to list recurring cards: {err}"))
                    }
                }
            }
            "recurring_instantiate" => {
                let Some(def_id) = arguments["def_id"].as_str() else {
                    return ToolOutput::error("def_id is required for recurring_instantiate");
                };
                match self
                    .service
                    .instantiate_recurring(board_id, def_id, actor)
                    .await
                {
                    Ok(card) => ToolOutput::ok(format!(
                        "Instantiated recurring card '{}' ({})",
                        card.title, card.id
                    ))
                    .with_structured(serde_json::to_value(card).unwrap_or_default()),
                    Err(err) => {
                        ToolOutput::error(format!("Failed to instantiate: {err}"))
                    }
                }
            }
            "wip_set" => {
                let Some(Value::Object(map)) = arguments.get("limits") else {
                    return ToolOutput::error(
                        "limits is required for wip_set (column name -> limit)",
                    );
                };
                let mut limits = std::collections::BTreeMap::new();
                for (column, value) in map {
                    let Some(limit) = value.as_u64() else {
                        return ToolOutput::error(format!(
                            "WIP limit for column '{column}' must be an integer"
                        ));
                    };
                    limits.insert(column.clone(), limit as usize);
                }
                match self.service.set_wip_limits(board_id, limits, "agent").await {
                    Ok(limits) => ToolOutput::ok(format!("WIP limits set for board '{board_id}'"))
                        .with_structured(json!({ "limits": limits })),
                    Err(err) => ToolOutput::error(format!("Failed to set WIP limits: {err}")),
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

pub(crate) fn humantime_word(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{:.1}h", seconds as f64 / 3600.0)
    } else if seconds >= 60 {
        format!("{}m", seconds / 60)
    } else {
        format!("{seconds}s")
    }
}

#[cfg(test)]
mod plugin_format_tests {
    use super::*;
    use phoenix_plugin_sdk::ApiRouteContribution;

    #[test]
    fn kanban_plugin_id_service_and_required_route_are_unchanged() {
        let plugin = KanbanPlugin::new();
        let manifest = plugin.manifest();
        assert_eq!(manifest.id, "phoenix.kanban.core");
        assert_eq!(KanbanPlugin::ID, "phoenix.kanban.core");
        assert_eq!(KanbanPlugin::SERVICE, "phoenix.kanban.service");

        let namespace = format!("/api/plugins/{}/v1", KanbanPlugin::ID);
        assert_eq!(namespace, "/api/plugins/phoenix.kanban.core/v1");
        // The activation path registers exactly this required contribution.
        let contribution = ApiRouteContribution::new_required(
            KanbanPlugin::ID,
            namespace.clone(),
            (),
        )
        .expect("the Kanban surface stays a valid required route");
        assert_eq!(contribution.plugin_id(), KanbanPlugin::ID);
        assert_eq!(contribution.namespace(), namespace);
        assert!(contribution.required());
        assert!(manifest.requested_permissions.contains("services.register"));
        assert!(manifest.requested_permissions.contains("tools.register"));
        assert!(manifest.requested_permissions.contains("routes.register"));
        assert!(manifest.capabilities.iter().any(|capability| capability == "kanban.card.create"));
        assert!(manifest.capabilities.iter().any(|capability| capability == "kanban.card.move"));
    }
}
