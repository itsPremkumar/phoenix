use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginNode {
    pub id: String,
    pub name: String,
    pub version: String,
    pub runtime_type: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityNode {
    pub id: String,
    pub plugin_id: String,
    pub name: String,
    pub risk_level: String,
    pub required_permissions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolNode {
    pub id: String,
    pub capability_id: String,
    pub name: String,
    pub description: String,
    pub is_idempotent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionScopeNode {
    pub id: String,
    pub resource_class: String,
    pub action: String,
}
