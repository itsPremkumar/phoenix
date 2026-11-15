//! The project's local file tool (`project_files_manage`).
//!
//! A project bound to a folder is where the agent's work products live. This
//! tool reads and writes INSIDE that folder and nowhere else: every path is
//! resolved through a [`PathJail`] built from the host's configured
//! `[security] workspace_roots`, the same containment the fs builtins obey.
//! A project without a bound folder refuses file work rather than guessing
//! where the files should go.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolSpec};
use phoenix_plugin_sdk::{PhoenixTool, PhoenixToolContext};
use phoenix_security::PathJail;
use serde_json::{json, Value};

use crate::services::ProjectService;

pub const PROJECT_FILES_TOOL: &str = "project_files_manage";

/// The project's local file tool.
pub struct ProjectFilesTool {
    service: Arc<ProjectService>,
    roots: Vec<PathBuf>,
    /// The owner scope projects are read from (the host's local owner).
    owner_id: String,
    read_only: bool,
}

impl ProjectFilesTool {
    pub fn new(
        service: Arc<ProjectService>,
        roots: Vec<PathBuf>,
        owner_id: impl Into<String>,
        read_only: bool,
    ) -> Self {
        Self {
            service,
            roots,
            owner_id: owner_id.into(),
            read_only,
        }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            PROJECT_FILES_TOOL,
            "List, read, write, move, or delete files inside a project's bound local folder. The project must have a folder bound (set at creation or edit), and every path stays inside the host's allowed workspace roots.",
            json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["list", "read", "write", "mkdir", "move", "delete"]
                    },
                    "project_id": { "type": "string" },
                    "path": { "type": "string", "description": "Relative to the project folder, or an absolute path inside an allowed workspace root" },
                    "content": { "type": "string" },
                    "to_path": { "type": "string", "description": "Destination for move" },
                    "max_bytes": { "type": "integer", "default": 131072 }
                },
                "required": ["action", "project_id"]
            }),
            RiskLevel::Mutating,
        )
        .with_timeout_ms(15_000)
        .with_max_output_bytes(512 * 1024)
        .with_categories(&["projects", "files"])
    }

    fn jail(&self) -> Result<PathJail, String> {
        if self.roots.is_empty() {
            return Err(
                "no [security] workspace_roots are configured: file work needs at least one allowed root"
                    .to_string(),
            );
        }
        PathJail::new(self.roots.iter().cloned()).map_err(|error| error.to_string())
    }

    /// The project's bound folder, resolved inside the jail.
    async fn project_folder(
        &self,
        jail: &PathJail,
        project_id: &str,
    ) -> Result<PathBuf, String> {
        let project = self
            .service
            .get_project(&self.owner_id, project_id)
            .await
            .map_err(|error| error.to_string())?;
        let folder = project.folder.clone().unwrap_or_default();
        if folder.trim().is_empty() {
            return Err(format!(
                "project '{project_id}' has no folder bound — set one in the project editor before file work"
            ));
        }
        let folder = PathBuf::from(folder.trim());
        // The folder itself must be inside an allowed root; create it on
        // demand so a freshly bound project can start empty.
        if folder.exists() {
            jail.resolve_existing(&folder)
                .map_err(|error| error.to_string())?;
        } else {
            jail.resolve_for_write(&folder)
                .map_err(|error| error.to_string())?;
            std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        }
        Ok(folder)
    }
}

#[async_trait]
impl PhoenixTool for ProjectFilesTool {
    fn plugin_id(&self) -> &str {
        crate::ProjectsPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> phoenix_core::ToolOutput {
        self.run(arguments).await
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        _context: &PhoenixToolContext,
    ) -> phoenix_core::ToolOutput {
        self.run(arguments).await
    }
}

impl ProjectFilesTool {
    async fn run(&self, arguments: &Value) -> phoenix_core::ToolOutput {
        use phoenix_core::ToolOutput;
        let Some(project_id) = arguments["project_id"].as_str() else {
            return ToolOutput::error("project_id is required");
        };
        let Some(action) = arguments["action"].as_str() else {
            return ToolOutput::error("action is required");
        };
        let jail = match self.jail() {
            Ok(jail) => jail,
            Err(error) => return ToolOutput::error(error),
        };
        let folder = match self.project_folder(&jail, project_id).await {
            Ok(folder) => folder,
            Err(error) => return ToolOutput::error(error),
        };
        let relative = arguments["path"].as_str().unwrap_or("");
        let target = if relative.trim().is_empty() {
            folder.clone()
        } else {
            folder.join(relative.trim())
        };
        match action {
            "list" => {
                let max = arguments["max_bytes"].as_u64().unwrap_or(500) as usize;
                match jail.list_dir_bounded(&target, max.clamp(1, 2000)) {
                    Ok((entries, truncated)) => {
                        let listed: Vec<Value> = entries
                            .iter()
                            .map(|(name, kind)| {
                                json!({ "name": name.to_string_lossy(), "kind": kind })
                            })
                            .collect();
                        ToolOutput::ok(format!(
                            "Listed {} entr{} in the project folder",
                            listed.len(),
                            if listed.len() == 1 { "y" } else { "ies" }
                        ))
                        .with_structured(json!({
                            "project_id": project_id,
                            "folder": folder.display().to_string(),
                            "entries": listed,
                            "truncated": truncated,
                        }))
                    }
                    Err(error) => ToolOutput::error(format!("Failed to list: {error}")),
                }
            }
            "read" => {
                let max = arguments["max_bytes"].as_u64().unwrap_or(131_072) as usize;
                match jail.read_file(&target, max.clamp(1, 2 * 1024 * 1024)) {
                    Ok(bytes) => ToolOutput::ok(format!(
                        "Read {} bytes from '{}'",
                        bytes.len(),
                        target.display()
                    ))
                    .with_structured(json!({
                        "path": target.display().to_string(),
                        "bytes": bytes.len(),
                        "content": String::from_utf8_lossy(&bytes),
                    })),
                    Err(error) => ToolOutput::error(format!("Failed to read: {error}")),
                }
            }
            "write" => {
                if self.read_only {
                    return ToolOutput::error(
                        "this installation is read_only: file writes are refused",
                    );
                }
                let Some(content) = arguments["content"].as_str() else {
                    return ToolOutput::error("content is required for write action");
                };
                match jail.write_file(&target, content.as_bytes()) {
                    Ok(created) => ToolOutput::ok(format!(
                        "{} '{}'",
                        if created { "Created" } else { "Updated" },
                        target.display()
                    ))
                    .with_structured(json!({
                        "path": target.display().to_string(),
                        "bytes": content.len(),
                    })),
                    Err(error) => ToolOutput::error(format!("Failed to write: {error}")),
                }
            }
            "mkdir" => {
                if self.read_only {
                    return ToolOutput::error(
                        "this installation is read_only: folder creation is refused",
                    );
                }
                match jail.resolve_for_write(&target) {
                    Ok(resolved) => match std::fs::create_dir_all(&resolved) {
                        Ok(()) => ToolOutput::ok(format!("Created folder '{}'", target.display())),
                        Err(error) => ToolOutput::error(format!("Failed to create folder: {error}")),
                    },
                    Err(error) => ToolOutput::error(format!("Path refused: {error}")),
                }
            }
            "move" => {
                if self.read_only {
                    return ToolOutput::error("this installation is read_only: moves are refused");
                }
                let Some(to_path) = arguments["to_path"].as_str() else {
                    return ToolOutput::error("to_path is required for move action");
                };
                let destination = folder.join(to_path.trim());
                let (resolved_from, resolved_to) =
                    match (jail.resolve_existing(&target), jail.resolve_for_write(&destination)) {
                        (Ok(from), Ok(to)) => (from, to),
                        (Err(error), _) | (_, Err(error)) => {
                            return ToolOutput::error(format!("Path refused: {error}"))
                        }
                    };
                match std::fs::rename(&resolved_from, &resolved_to) {
                    Ok(()) => ToolOutput::ok(format!(
                        "Moved '{}' to '{}'",
                        target.display(),
                        destination.display()
                    )),
                    Err(error) => ToolOutput::error(format!("Failed to move: {error}")),
                }
            }
            "delete" => {
                if self.read_only {
                    return ToolOutput::error("this installation is read_only: deletes are refused");
                }
                let resolved = match jail.resolve_existing(&target) {
                    Ok(resolved) => resolved,
                    Err(error) => return ToolOutput::error(format!("Path refused: {error}")),
                };
                if resolved == jail.primary_root() {
                    return ToolOutput::error("refusing to delete a workspace root");
                }
                let result = if resolved.is_dir() {
                    std::fs::remove_dir_all(&resolved)
                } else {
                    std::fs::remove_file(&resolved)
                };
                match result {
                    Ok(()) => ToolOutput::ok(format!("Deleted '{}'", target.display())),
                    Err(error) => ToolOutput::error(format!("Failed to delete: {error}")),
                }
            }
            other => ToolOutput::error(format!("Unsupported project file action: {other}")),
        }
    }
}
