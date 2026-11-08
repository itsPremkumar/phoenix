//! Language server seam (phoenix.lsp).
//!
//! Navigation is a capability, not a subprocess: the tool keeps one stable schema
//! and a provider answers it. Swapping a stdio language server for a remote one
//! changes the provider, never the model-facing contract.
//!
//! With no provider registered the tool returns LSP_UNAVAILABLE instead of
//! changing its schema, so a deployment that omits language servers still has a
//! predictable tool list.

use std::collections::BTreeMap;
use std::sync::Mutex;

use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

/// The service name.
pub const LSP_SERVICE: &str = "lsp.service";
/// The tool name.
pub const LSP_TOOL: &str = "lsp";
/// The structured error code for a missing provider.
pub const UNAVAILABLE_CODE: &str = "LSP_UNAVAILABLE";

/// What the caller wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LspOperation {
    /// Where is this symbol defined.
    Definition,
    /// Who references this symbol.
    References,
    /// What does the language server say about this position.
    Hover,
    /// Symbols in one file.
    Symbols,
}

impl LspOperation {
    /// Parse a caller label.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "definition" => Self::Definition,
            "references" => Self::References,
            "hover" => Self::Hover,
            "symbols" => Self::Symbols,
            _ => return None,
        })
    }

    /// A stable label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Definition => "definition",
            Self::References => "references",
            Self::Hover => "hover",
            Self::Symbols => "symbols",
        }
    }
}

/// One source location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspLocation {
    /// File path.
    pub path: String,
    /// One-based line.
    pub line: u32,
    /// One-based column.
    pub column: u32,
}

/// One navigation query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspQueryRequest {
    /// Operation.
    pub operation: LspOperation,
    /// File path.
    pub path: String,
    /// One-based line.
    pub line: u32,
    /// One-based column.
    pub column: u32,
}

/// The provider's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspQueryResult {
    /// Locations, for definition and references.
    #[serde(default)]
    pub locations: Vec<LspLocation>,
    /// Text, for hover and symbols.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

/// Why a query failed.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LspError {
    /// No provider is selected.
    #[error("LSP_UNAVAILABLE: no language server provider is registered")]
    Unavailable,
    /// The named provider does not exist.
    #[error("LSP_UNAVAILABLE: provider {0} is not registered")]
    UnknownProvider(String),
    /// The provider failed.
    #[error("language server query failed: {0}")]
    Query(String),
}

/// A language server provider.
pub trait LspProvider: Send + Sync {
    /// Provider name.
    fn name(&self) -> &str;
    /// Answer one query.
    fn query(&self, request: &LspQueryRequest) -> Result<LspQueryResult, LspError>;
}

/// The provider registry.
#[derive(Default)]
pub struct LspService {
    providers: Mutex<BTreeMap<String, std::sync::Arc<dyn LspProvider>>>,
    active: Mutex<Option<String>>,
}

impl std::fmt::Debug for LspService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LspService")
    }
}

impl LspService {
    /// Build an empty service.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register one provider.
    pub fn register(&self, provider: std::sync::Arc<dyn LspProvider>) -> Result<(), LspError> {
        let name = provider.name().to_string();
        let mut providers = self
            .providers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if providers.contains_key(&name) {
            return Err(LspError::Query(format!(
                "provider {name} is already registered"
            )));
        }
        providers.insert(name, provider);
        Ok(())
    }

    /// Select the active provider.
    pub fn select(&self, name: &str) -> Result<(), LspError> {
        let providers = self
            .providers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !providers.contains_key(name) {
            return Err(LspError::UnknownProvider(name.to_string()));
        }
        *self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(name.to_string());
        Ok(())
    }

    /// The active provider name.
    pub fn active_name(&self) -> Option<String> {
        self.active
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Answer one query through the active provider.
    pub fn query(&self, request: &LspQueryRequest) -> Result<LspQueryResult, LspError> {
        let active = self.active_name().ok_or(LspError::Unavailable)?;
        let providers = self
            .providers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let provider = providers
            .get(&active)
            .ok_or(LspError::UnknownProvider(active))?;
        provider.query(request)
    }
}

/// The tool.
pub struct LspTool {
    service: std::sync::Arc<LspService>,
}

impl LspTool {
    /// Build the tool.
    pub fn new(service: std::sync::Arc<LspService>) -> Self {
        Self { service }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            LSP_TOOL,
            "Ask the language server for a definition, references, hover text or file symbols.",
            json!({
                "type": "object",
                "properties": {
                    "operation": {"type": "string", "enum": ["definition", "references", "hover", "symbols"]},
                    "path": {"type": "string"},
                    "line": {"type": "integer", "minimum": 1},
                    "column": {"type": "integer", "minimum": 1}
                },
                "required": ["operation", "path"],
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(30_000)
        .with_categories(&["code", "navigation"])
        .with_idempotent(true)
        .with_source(ToolSource::Plugin {
            plugin: LspPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for LspTool {
    fn plugin_id(&self) -> &str {
        LspPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let Some(operation) = arguments
            .get("operation")
            .and_then(Value::as_str)
            .and_then(LspOperation::parse)
        else {
            return ToolOutput::error("operation must be definition, references, hover or symbols");
        };
        let Some(path) = arguments.get("path").and_then(Value::as_str) else {
            return ToolOutput::error("path is required");
        };
        let request = LspQueryRequest {
            operation,
            path: path.to_string(),
            line: arguments.get("line").and_then(Value::as_u64).unwrap_or(1) as u32,
            column: arguments.get("column").and_then(Value::as_u64).unwrap_or(1) as u32,
        };
        match self.service.query(&request) {
            Ok(result) => {
                let mut content = format!("{} result(s)", result.locations.len());
                for location in &result.locations {
                    content.push_str(&format!(
                        "\n- {}:{}:{}",
                        location.path, location.line, location.column
                    ));
                }
                if let Some(text) = &result.content {
                    content.push('\n');
                    content.push_str(text);
                }
                ToolOutput::ok(content)
                    .with_structured(serde_json::to_value(&result).unwrap_or(Value::Null))
            }
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

/// The plugin (phoenix.lsp).
pub struct LspPlugin {
    manifest: PluginManifest,
    service: std::sync::Arc<LspService>,
}

impl LspPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.lsp";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "lsp"));
        manifest.capabilities.extend([
            "lsp.navigation".to_string(),
            "lsp.provider_registry".to_string(),
        ]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "tools.register".to_string(),
        ]);
        Self {
            manifest,
            service: std::sync::Arc::new(LspService::new()),
        }
    }

    /// The shared service.
    pub fn service(&self) -> std::sync::Arc<LspService> {
        self.service.clone()
    }
}

impl Default for LspPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for LspPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(LSP_SERVICE, self.service.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(LspTool::new(self.service.clone())))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Stub;

    impl LspProvider for Stub {
        fn name(&self) -> &str {
            "stub"
        }

        fn query(&self, request: &LspQueryRequest) -> Result<LspQueryResult, LspError> {
            if request.path.is_empty() {
                return Err(LspError::Query("path is empty".into()));
            }
            Ok(LspQueryResult {
                locations: vec![LspLocation {
                    path: request.path.clone(),
                    line: request.line,
                    column: request.column,
                }],
                content: None,
            })
        }
    }

    fn request() -> LspQueryRequest {
        LspQueryRequest {
            operation: LspOperation::Definition,
            path: "src/lib.rs".into(),
            line: 3,
            column: 7,
        }
    }

    #[test]
    fn a_registered_and_selected_provider_answers() {
        let service = LspService::new();
        service.register(std::sync::Arc::new(Stub)).unwrap();
        service.select("stub").unwrap();
        let result = service.query(&request()).unwrap();
        assert_eq!(result.locations.len(), 1);
        assert_eq!(result.locations[0].line, 3);
    }

    #[test]
    fn without_a_selection_the_seam_reports_unavailable() {
        let service = LspService::new();
        service.register(std::sync::Arc::new(Stub)).unwrap();
        assert_eq!(
            service.query(&request()).unwrap_err(),
            LspError::Unavailable
        );
        assert_eq!(service.active_name(), None);
    }

    #[test]
    fn selecting_an_unknown_provider_fails() {
        let service = LspService::new();
        assert!(matches!(
            service.select("missing"),
            Err(LspError::UnknownProvider(_))
        ));
    }

    #[test]
    fn duplicate_provider_names_are_refused() {
        let service = LspService::new();
        service.register(std::sync::Arc::new(Stub)).unwrap();
        assert!(service.register(std::sync::Arc::new(Stub)).is_err());
    }

    #[test]
    fn operation_labels_round_trip() {
        for operation in [
            LspOperation::Definition,
            LspOperation::References,
            LspOperation::Hover,
            LspOperation::Symbols,
        ] {
            assert_eq!(LspOperation::parse(operation.as_str()), Some(operation));
        }
        assert_eq!(LspOperation::parse("rename"), None);
    }

    #[tokio::test]
    async fn the_tool_reports_unavailable_without_a_provider() {
        let plugin = LspPlugin::new();
        let tool = LspTool::new(plugin.service());
        let output = tool
            .execute(&json!({"operation": "definition", "path": "src/lib.rs"}))
            .await;
        assert!(output.is_error);
        assert!(output.content.contains(UNAVAILABLE_CODE));
    }

    #[tokio::test]
    async fn the_plugin_registers_the_tool() {
        let plugin = LspPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        grants.insert("tools.register".to_string());
        let context = PluginContext::for_test(LspPlugin::ID, grants);
        plugin.activate(context.clone()).await.unwrap();
        assert!(context.tool_names().contains(&LSP_TOOL.to_string()));
    }
}
