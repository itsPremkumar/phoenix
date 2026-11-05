//! Declarative Plugin Manifest (`phoenix.plugin.yaml`) Specification & Parser.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginRuntimeType {
    Wasm,
    NativeProcess,
    RemoteMcp,
    AgentToAgent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityDeclaration {
    pub id: String,
    pub description: Option<String>,
    pub risk: RiskLevel,
    #[serde(default)]
    pub input_schema: Option<Value>,
    #[serde(default)]
    pub output_schema: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceDeclaration {
    pub id: String,
    pub description: Option<String>,
    pub events: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelDeclaration {
    pub id: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NetworkPermissions {
    pub mode: String, // "allowlist" | "deny_all"
    pub hosts: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FilesystemPermissions {
    pub read: Vec<String>,
    pub write: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginPermissions {
    #[serde(default)]
    pub network: NetworkPermissions,
    #[serde(default)]
    pub filesystem: FilesystemPermissions,
    #[serde(default)]
    pub secrets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceQuotas {
    pub max_concurrency: usize,
    pub max_cpu_seconds: u64,
    pub max_memory_mb: u64,
}

impl Default for ResourceQuotas {
    fn default() -> Self {
        Self {
            max_concurrency: 4,
            max_cpu_seconds: 60,
            max_memory_mb: 256,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginMetadata {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub publisher: String,
    pub license: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginSpec {
    pub category: String,
    pub runtime_type: PluginRuntimeType,
    pub entrypoint: String,
    pub timeout_seconds: u64,
    pub memory_mb: u64,
    pub capabilities: Vec<CapabilityDeclaration>,
    #[serde(default)]
    pub sources: Vec<SourceDeclaration>,
    #[serde(default)]
    pub channels: Vec<ChannelDeclaration>,
    #[serde(default)]
    pub permissions: PluginPermissions,
    #[serde(default)]
    pub resources: ResourceQuotas,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniversalPluginManifest {
    pub api_version: String,
    pub kind: String,
    pub metadata: PluginMetadata,
    pub spec: PluginSpec,
}

impl UniversalPluginManifest {
    /// Parses a JSON plugin manifest string.
    pub fn from_json(json_str: &str) -> Result<Self, String> {
        serde_json::from_str(json_str).map_err(|e| format!("Manifest schema validation error: {e}"))
    }

    /// Validates declared permissions against a requested host capability.
    pub fn allows_network_host(&self, host: &str) -> bool {
        if self.spec.permissions.network.mode == "deny_all" {
            return false;
        }
        self.spec
            .permissions
            .network
            .hosts
            .iter()
            .any(|h| h == host || h == "*")
    }
}
