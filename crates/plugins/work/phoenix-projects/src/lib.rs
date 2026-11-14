//! Phoenix Projects Plugin (`phoenix.projects.core`).
//!
//! Enterprise Project OS, Multi-Agent Collaboration, Crew Operations, and Living Specs Plugin.

pub mod api;
pub mod domain;
pub mod files_tool;
pub mod services;
pub mod storage;

pub use api::create_projects_router;
pub use files_tool::{ProjectFilesTool, PROJECT_FILES_TOOL};
pub use domain::*;
pub use services::*;
pub use storage::*;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest,
};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct ProjectsPlugin {
    manifest: PluginManifest,
    service: Option<Arc<ProjectService>>,
    /// The host's allowed workspace roots; the project files tool is jailed
    /// to them. Empty means the tool refuses file work until roots exist.
    file_roots: Vec<std::path::PathBuf>,
    file_read_only: bool,
}

impl ProjectsPlugin {
    pub const ID: &'static str = "phoenix.projects.core";
    pub const SERVICE: &'static str = "phoenix.projects.service";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("workspace", "collaboration"));
        manifest.capabilities.extend([
            "projects.manage".into(),
            "projects.membership".into(),
            "projects.crew".into(),
            "projects.decisions".into(),
            "projects.goals".into(),
            "projects.locks".into(),
            "projects.events".into(),
            "projects.approvals".into(),
        ]);
        manifest.requested_permissions.extend([
            "projects.write".into(),
            "projects.read".into(),
            "tools.register".into(),
            "services.register".into(),
            "routes.register".into(),
        ]);

        Self {
            manifest,
            service: None,
            file_roots: Vec::new(),
            file_read_only: false,
        }
    }

    /// Give the project files tool its allowed workspace roots.
    ///
    /// Called by the host with `[security] workspace_roots`; the tool refuses
    /// file work until at least one root is configured.
    pub fn with_file_roots(mut self, roots: Vec<std::path::PathBuf>) -> Self {
        self.file_roots = roots;
        self
    }

    /// Mirror the host's read_only posture for file writes.
    pub fn with_file_read_only(mut self, read_only: bool) -> Self {
        self.file_read_only = read_only;
        self
    }

    pub fn with_service(mut self, service: Arc<ProjectService>) -> Self {
        self.service = Some(service);
        self
    }
}

impl Default for ProjectsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

struct ProjectManageTool {
    service: Arc<ProjectService>,
}

#[async_trait]
impl PhoenixTool for ProjectManageTool {
    fn plugin_id(&self) -> &str {
        ProjectsPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        let mut spec = ToolSpec::new(
            "project_manage",
            "Create, inspect, edit, archive, restore, or delete projects; staff or unstaff bots on a project; record decisions; acquire or release coordination locks; and read the project event log in Phoenix Project OS.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "get", "create", "update", "archive", "restore", "delete", "join", "leave", "decide", "lock_acquire", "lock_release", "events"]
                    },
                    "owner_id": { "type": "string", "default": "local" },
                    "project_id": { "type": "string" },
                    "name": { "type": "string" },
                    "instructions": { "type": "string" },
                    "company_id": { "type": "string" },
                    "folder": { "type": "string" },
                    "bot_name": { "type": "string" },
                    "role": { "type": "string" },
                    "title": { "type": "string" },
                    "decision": { "type": "string" },
                    "resource": { "type": "string" },
                    "lock_id": { "type": "string" },
                    "limit": { "type": "integer", "default": 20 }
                },
                "required": ["action"]
            }),
            RiskLevel::Mutating,
        );
        spec.timeout_ms = 10_000;
        spec.max_output_bytes = 8192;
        spec.categories = vec!["projects".into(), "workspace".into()];
        spec
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let action = arguments["action"].as_str().unwrap_or("list");
        let owner_id = arguments["owner_id"].as_str().unwrap_or("local");
        match action {
            "list" => match self.service.list_projects(owner_id, None).await {
                Ok(projects) => ToolOutput::ok(format!("Found {} projects", projects.len()))
                    .with_structured(json!({ "projects": projects })),
                Err(err) => ToolOutput::error(format!("Failed to list projects: {err}")),
            },
            "get" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for get action");
                };
                match self.service.get_project(owner_id, project_id).await {
                    Ok(proj) => ToolOutput::ok(format!("Project '{}'", proj.name))
                        .with_structured(serde_json::to_value(proj).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to get project: {err}")),
                }
            }
            "create" => {
                let Some(name) = arguments["name"].as_str() else {
                    return ToolOutput::error("name is required for create action");
                };
                let instructions = arguments["instructions"].as_str().unwrap_or("");
                let company_id = arguments["company_id"].as_str();
                let folder = arguments["folder"].as_str();
                match self
                    .service
                    .create_project_in(
                        owner_id,
                        name,
                        instructions,
                        None,
                        company_id,
                        folder,
                    )
                    .await
                {
                    Ok(proj) => {
                        ToolOutput::ok(format!("Created project '{}' ({})", proj.name, proj.id))
                            .with_structured(serde_json::to_value(proj).unwrap_or_default())
                    }
                    Err(err) => ToolOutput::error(format!("Failed to create project: {err}")),
                }
            }
            "update" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for update action");
                };
                let patch = ProjectPatch {
                    name: arguments["name"].as_str().map(str::to_string),
                    instructions: arguments["instructions"].as_str().map(str::to_string),
                    presentation: None,
                    company_id: arguments.get("company_id").map(|value| {
                        value.as_str().map(str::to_string)
                    }),
                    folder: arguments
                        .get("folder")
                        .map(|value| value.as_str().map(str::to_string)),
                };
                match self
                    .service
                    .patch_project(owner_id, project_id, patch)
                    .await
                {
                    Ok(proj) => {
                        ToolOutput::ok(format!("Updated project '{}' ({})", proj.name, proj.id))
                            .with_structured(serde_json::to_value(proj).unwrap_or_default())
                    }
                    Err(err) => ToolOutput::error(format!("Failed to update project: {err}")),
                }
            }
            "archive" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for archive action");
                };
                match self.service.archive_project(owner_id, project_id).await {
                    Ok(proj) => ToolOutput::ok(format!("Archived project '{}'", proj.name))
                        .with_structured(serde_json::to_value(proj).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to archive project: {err}")),
                }
            }
            "restore" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for restore action");
                };
                match self.service.restore_project(owner_id, project_id).await {
                    Ok(proj) => ToolOutput::ok(format!("Restored project '{}'", proj.name))
                        .with_structured(serde_json::to_value(proj).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to restore project: {err}")),
                }
            }
            "delete" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for delete action");
                };
                match self.service.delete_project(owner_id, project_id).await {
                    Ok(true) => ToolOutput::ok(format!("Deleted project '{project_id}'")),
                    Ok(false) => ToolOutput::error(format!("Project '{project_id}' not found")),
                    Err(err) => ToolOutput::error(format!("Failed to delete project: {err}")),
                }
            }
            "join" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for join action");
                };
                let Some(bot_name) = arguments["bot_name"].as_str() else {
                    return ToolOutput::error("bot_name is required for join action");
                };
                let role = arguments["role"].as_str().unwrap_or("contributor");
                match self
                    .service
                    .join(owner_id, project_id, bot_name, role)
                    .await
                {
                    Ok(member) => {
                        ToolOutput::ok(format!("Bot '{bot_name}' joined '{project_id}' as {role}"))
                            .with_structured(serde_json::to_value(member).unwrap_or_default())
                    }
                    Err(err) => ToolOutput::error(format!("Failed to join project: {err}")),
                }
            }
            "leave" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for leave action");
                };
                let Some(bot_name) = arguments["bot_name"].as_str() else {
                    return ToolOutput::error("bot_name is required for leave action");
                };
                match self.service.leave(project_id, bot_name).await {
                    Ok(true) => ToolOutput::ok(format!("Bot '{bot_name}' left '{project_id}'")),
                    Ok(false) => {
                        ToolOutput::error(format!("Bot '{bot_name}' is not a member of '{project_id}'"))
                    }
                    Err(err) => ToolOutput::error(format!("Failed to leave project: {err}")),
                }
            }
            "decide" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for decide action");
                };
                let Some(title) = arguments["title"].as_str() else {
                    return ToolOutput::error("title is required for decide action");
                };
                let Some(decision) = arguments["decision"].as_str() else {
                    return ToolOutput::error("decision is required for decide action");
                };
                let proposed_by = arguments["bot_name"]
                    .as_str()
                    .unwrap_or("agent");
                match self
                    .service
                    .create_decision(project_id, title, decision, proposed_by)
                    .await
                {
                    Ok(record) => ToolOutput::ok(format!("Decision recorded on '{project_id}'"))
                        .with_structured(serde_json::to_value(record).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to record decision: {err}")),
                }
            }
            "lock_acquire" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for lock_acquire action");
                };
                let Some(resource) = arguments["resource"].as_str() else {
                    return ToolOutput::error("resource is required for lock_acquire action");
                };
                let holder = arguments["bot_name"].as_str().unwrap_or("agent");
                match self.service.acquire_lock(project_id, resource, holder).await {
                    Ok(lock) => ToolOutput::ok(format!("Lock acquired on '{resource}'"))
                        .with_structured(serde_json::to_value(lock).unwrap_or_default()),
                    Err(err) => ToolOutput::error(format!("Failed to acquire lock: {err}")),
                }
            }
            "lock_release" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for lock_release action");
                };
                let Some(lock_id) = arguments["lock_id"].as_str() else {
                    return ToolOutput::error("lock_id is required for lock_release action");
                };
                match self
                    .service
                    .release_lock(project_id, lock_id, "agent")
                    .await
                {
                    Ok(true) => ToolOutput::ok(format!("Released lock {lock_id}")),
                    Ok(false) => ToolOutput::error(format!("Lock {lock_id} not found")),
                    Err(err) => ToolOutput::error(format!("Failed to release lock: {err}")),
                }
            }
            "events" => {
                let Some(project_id) = arguments["project_id"].as_str() else {
                    return ToolOutput::error("project_id is required for events action");
                };
                let limit = arguments["limit"].as_u64().unwrap_or(20) as usize;
                match self.service.list_events(project_id, limit).await {
                    Ok(events) => ToolOutput::ok(format!(
                        "Found {} events for '{project_id}'",
                        events.len()
                    ))
                    .with_structured(json!({ "project_id": project_id, "events": events })),
                    Err(err) => ToolOutput::error(format!("Failed to list events: {err}")),
                }
            }
            other => ToolOutput::error(format!("Unsupported project action: {other}")),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for ProjectsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        if let Some(service) = &self.service {
            let _ = context.register_service(Self::SERVICE, Arc::clone(service));
            let _ = context.register_tool(Arc::new(ProjectManageTool {
                service: Arc::clone(service),
            }));
            let _ = context.register_tool(Arc::new(ProjectFilesTool::new(
                Arc::clone(service),
                self.file_roots.clone(),
                "local",
                self.file_read_only,
            )));
            // The project board's HTTP surface is plugin-owned and required; a host that
            // cannot mount it fails this activation instead of hiding the surface.
            context
                .register_required_route(
                    format!("/api/plugins/{}/v1", Self::ID),
                    crate::create_projects_router(Arc::clone(service)),
                )
                .map_err(|error| error.to_string())?;
        }
        tracing::info!(plugin = Self::ID, "Projects plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Projects plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
