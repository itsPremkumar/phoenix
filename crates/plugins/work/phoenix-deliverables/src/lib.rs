//! Turn deliverables (phoenix.deliverables).
//!
//! The model declares what a turn hands to the user with the present tool. The
//! declaration is a delivery record: the file stays at its source path, and the
//! client renders the card. A delivery never copies, moves, or rewrites a file.
//!
//! The log is process-local and per session scope; the durable mirror is the
//! deliverables/presented session event the host appends.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PhoenixToolContext, PluginCategory, PluginContext, PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

/// The tool name.
pub const PRESENT_TOOL: &str = "present";
/// The log service name.
pub const DELIVERIES_SERVICE: &str = "deliverables.log";
/// The scope key used when the host supplies no thread identity.
pub const UNBOUND_SCOPE: &str = "session:unbound";
/// The most files one turn may present.
pub const MAX_FILES: usize = 4;

/// One file the model declared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresentedFile {
    /// Absolute path, or a path relative to the session working directory.
    pub path: String,
    /// Optional description supplied by the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One resolved delivery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredFile {
    /// Canonical absolute path on the host.
    pub absolute_path: String,
    /// Size in bytes at presentation time.
    pub bytes: u64,
    /// Optional description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// What one turn handed to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delivery {
    /// Monotonic delivery number inside this scope.
    pub turn: u64,
    /// The resolved files.
    pub files: Vec<DeliveredFile>,
}

/// Why a delivery was refused.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DeliveryError {
    /// No files, or too many.
    #[error("a delivery must name between 1 and {MAX_FILES} files")]
    Count,
    /// The path is empty or escapes the workspace.
    #[error("invalid delivery path: {0}")]
    Path(String),
    /// The path does not name a readable regular file.
    #[error("cannot deliver {path}: {reason}")]
    Unreadable {
        /// The path as submitted.
        path: String,
        /// What went wrong.
        reason: String,
    },
}

/// The per-scope delivery log.
#[derive(Debug, Default)]
pub struct DeliveryLog {
    turns: AtomicU64,
    deliveries: Mutex<HashMap<String, Delivery>>,
}

impl DeliveryLog {
    /// Build an empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolve and record one delivery.
    ///
    /// Paths are canonicalized, so a delivery names the file that is actually
    /// read; a relative path resolves against the current directory.
    pub fn present(
        &self,
        scope: impl Into<String>,
        files: Vec<PresentedFile>,
    ) -> Result<Delivery, DeliveryError> {
        if files.is_empty() || files.len() > MAX_FILES {
            return Err(DeliveryError::Count);
        }
        let mut resolved = Vec::with_capacity(files.len());
        for file in files {
            if file.path.trim().is_empty() {
                return Err(DeliveryError::Path("empty path".into()));
            }
            let path = PathBuf::from(&file.path);
            let canonical = std::fs::canonicalize(&path).map_err(|error| {
                DeliveryError::Unreadable {
                    path: file.path.clone(),
                    reason: error.to_string(),
                }
            })?;
            let metadata = std::fs::metadata(&canonical).map_err(|error| {
                DeliveryError::Unreadable {
                    path: file.path.clone(),
                    reason: error.to_string(),
                }
            })?;
            if !metadata.is_file() {
                return Err(DeliveryError::Unreadable {
                    path: file.path.clone(),
                    reason: "not a regular file".into(),
                });
            }
            resolved.push(DeliveredFile {
                absolute_path: canonical.to_string_lossy().into_owned(),
                bytes: metadata.len(),
                description: file.description,
            });
        }
        let turn = self.turns.fetch_add(1, Ordering::Relaxed) + 1;
        let delivery = Delivery {
            turn,
            files: resolved,
        };
        let mut deliveries = self
            .deliveries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        deliveries.insert(scope.into(), delivery.clone());
        Ok(delivery)
    }

    /// The latest delivery for one scope.
    pub fn latest(&self, scope: &str) -> Option<Delivery> {
        self.deliveries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(scope)
            .cloned()
    }

    /// Forget one scope's delivery.
    pub fn clear(&self, scope: &str) {
        self.deliveries
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(scope);
    }
}

fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn render(delivery: &Delivery) -> String {
    let mut out = format!("Delivered {} file(s):\n", delivery.files.len());
    for file in &delivery.files {
        out.push_str("- ");
        out.push_str(&display_path(Path::new(&file.absolute_path)));
        out.push_str(&format!(" ({} bytes)", file.bytes));
        if let Some(description) = &file.description {
            out.push_str(" - ");
            out.push_str(description);
        }
        out.push('\n');
    }
    out
}

/// The model-facing tool.
pub struct PresentTool {
    log: Arc<DeliveryLog>,
}

impl PresentTool {
    /// Build the tool over the shared log.
    pub fn new(log: Arc<DeliveryLog>) -> Self {
        Self { log }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            PRESENT_TOOL,
            "Hand one to four files to the user as this turn's deliverables. The file stays at its path; this only declares it and renders a card. Paths are absolute or relative to the working directory.",
            json!({
                "type": "object",
                "properties": {
                    "files": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": MAX_FILES,
                        "items": {
                            "type": "object",
                            "properties": {
                                "path": {"type": "string", "minLength": 1},
                                "description": {"type": "string", "maxLength": 300}
                            },
                            "required": ["path"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["files"],
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_max_output_bytes(64 * 1024)
        .with_categories(&["deliverables"])
        .with_idempotent(true)
        .with_source(ToolSource::Plugin {
            plugin: DeliverablesPlugin::ID.to_string(),
        })
    }

    /// The scope key for one invocation. Identity comes from the host.
    pub fn scope_for(context: &PhoenixToolContext) -> String {
        context
            .thread_id
            .map(|thread| thread.to_string())
            .unwrap_or_else(|| UNBOUND_SCOPE.to_string())
    }
}

#[async_trait]
impl PhoenixTool for PresentTool {
    fn plugin_id(&self) -> &str {
        DeliverablesPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        self.execute_with_context(arguments, &PhoenixToolContext::default())
            .await
    }

    async fn execute_with_context(
        &self,
        arguments: &Value,
        context: &PhoenixToolContext,
    ) -> ToolOutput {
        let Some(raw_files) = arguments.get("files").and_then(Value::as_array) else {
            return ToolOutput::error("files must be an array of {path, description} entries");
        };
        let mut files = Vec::with_capacity(raw_files.len());
        for raw in raw_files {
            let Some(path) = raw.get("path").and_then(Value::as_str) else {
                return ToolOutput::error("every file needs a path");
            };
            files.push(PresentedFile {
                path: path.to_string(),
                description: raw
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            });
        }
        let scope = Self::scope_for(context);
        match self.log.present(scope, files) {
            Ok(delivery) => ToolOutput::ok(render(&delivery)).with_structured(json!({
                "turn": delivery.turn,
                "files": delivery.files,
            })),
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

/// The plugin (phoenix.deliverables).
pub struct DeliverablesPlugin {
    manifest: PluginManifest,
    log: Arc<DeliveryLog>,
}

impl DeliverablesPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.deliverables";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("deliverables", "present"));
        manifest.capabilities.extend([
            "deliverables.present".to_string(),
            "tool.present".to_string(),
        ]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "tools.register".to_string(),
        ]);
        Self {
            manifest,
            log: Arc::new(DeliveryLog::new()),
        }
    }

    /// The shared log, for a client surface.
    pub fn log(&self) -> Arc<DeliveryLog> {
        self.log.clone()
    }
}

impl Default for DeliverablesPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PhoenixPlugin for DeliverablesPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(DELIVERIES_SERVICE, self.log.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(PresentTool::new(self.log.clone())))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("report.txt");
        std::fs::write(&path, "delivered").unwrap();
        (directory, path)
    }

    #[tokio::test]
    async fn presenting_records_a_resolved_delivery() {
        let (_directory, path) = fixture();
        let log = Arc::new(DeliveryLog::new());
        let tool = PresentTool::new(log.clone());
        let output = tool
            .execute(&json!({"files": [{"path": path.to_string_lossy(), "description": "the report"}]}))
            .await;
        assert!(!output.is_error, "{}", output.content);
        let delivery = log.latest(UNBOUND_SCOPE).unwrap();
        assert_eq!(delivery.files.len(), 1);
        assert_eq!(delivery.files[0].bytes, "delivered".len() as u64);
        assert!(Path::new(&delivery.files[0].absolute_path).is_absolute());
    }

    #[tokio::test]
    async fn a_missing_file_is_refused() {
        let (_directory, path) = fixture();
        let log = Arc::new(DeliveryLog::new());
        let tool = PresentTool::new(log.clone());
        let missing = path.with_file_name("nope.txt");
        let output = tool
            .execute(&json!({"files": [{"path": missing.to_string_lossy()}]}))
            .await;
        assert!(output.is_error);
        assert!(log.latest(UNBOUND_SCOPE).is_none());
    }

    #[tokio::test]
    async fn a_directory_is_refused() {
        let (directory, _path) = fixture();
        let log = Arc::new(DeliveryLog::new());
        let tool = PresentTool::new(log);
        let output = tool
            .execute(&json!({"files": [{"path": directory.path().to_string_lossy()}]}))
            .await;
        assert!(output.is_error);
        assert!(output.content.contains("not a regular file"));
    }

    #[tokio::test]
    async fn more_than_four_files_is_refused() {
        let (_directory, path) = fixture();
        let log = Arc::new(DeliveryLog::new());
        let tool = PresentTool::new(log);
        let one = path.to_string_lossy().to_string();
        let output = tool
            .execute(&json!({"files": [
                {"path": one.clone()},
                {"path": one.clone()},
                {"path": one.clone()},
                {"path": one.clone()},
                {"path": one}
            ]}))
            .await;
        assert!(output.is_error);
    }

    #[tokio::test]
    async fn turn_numbers_advance_per_delivery() {
        let (_directory, path) = fixture();
        let log = Arc::new(DeliveryLog::new());
        let files = vec![PresentedFile {
            path: path.to_string_lossy().into_owned(),
            description: None,
        }];
        let first = log.present("thread-a", files.clone()).unwrap();
        let second = log.present("thread-a", files).unwrap();
        assert_eq!(first.turn, 1);
        assert_eq!(second.turn, 2);
        assert_eq!(log.latest("thread-a").unwrap().turn, 2);
    }

    #[tokio::test]
    async fn the_plugin_registers_tool_and_service() {
        let plugin = DeliverablesPlugin::new();
        let mut grants = BTreeSet::new();
        grants.insert("services.register".to_string());
        grants.insert("tools.register".to_string());
        let context = PluginContext::for_test(DeliverablesPlugin::ID, grants);
        plugin.activate(context.clone()).await.unwrap();
        assert!(context.tool_names().contains(&PRESENT_TOOL.to_string()));
        assert!(plugin.log().latest(UNBOUND_SCOPE).is_none());
    }
}
