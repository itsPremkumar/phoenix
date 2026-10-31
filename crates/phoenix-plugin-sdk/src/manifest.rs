//! Version-one manifest and operator configuration compatibility contracts.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PLUGIN_API_VERSION: u32 = 1;

/// Inventory metadata, never an authorization grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginCategory {
    pub category: String,
    pub subcategory: String,
}

impl PluginCategory {
    pub fn new(category: impl Into<String>, subcategory: impl Into<String>) -> Self {
        Self {
            category: category.into(),
            subcategory: subcategory.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub version: String,
    pub api_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<PluginCategory>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub requested_permissions: BTreeSet<String>,
}

impl PluginManifest {
    pub fn new(id: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            api_version: PLUGIN_API_VERSION,
            category: None,
            dependencies: Vec::new(),
            capabilities: Vec::new(),
            requested_permissions: BTreeSet::new(),
        }
    }
}

/// Operator authority is separate from author-owned manifest metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginActivation {
    pub enabled: bool,
    pub order: i32,
    pub grants: BTreeSet<String>,
    pub accessible_services: BTreeSet<String>,
    pub settings: Value,
}

impl Default for PluginActivation {
    fn default() -> Self {
        Self {
            enabled: true,
            order: 0,
            grants: BTreeSet::new(),
            accessible_services: BTreeSet::new(),
            settings: Value::Object(Default::default()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginState {
    Active,
    Disabled,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PluginStatus {
    pub id: String,
    pub version: String,
    pub category: Option<PluginCategory>,
    pub dependencies: Vec<String>,
    pub capabilities: Vec<String>,
    pub requested_permissions: Vec<String>,
    pub granted_permissions: Vec<String>,
    pub state: PluginState,
    pub failure_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginHealth {
    pub id: String,
    pub healthy: bool,
    pub message: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn legacy_manifest_and_activation_keep_their_shape() {
        let manifest: PluginManifest = serde_json::from_value(json!({
            "id": "legacy.plugin", "version": "1.0.0", "api_version": 1,
        }))
        .unwrap();
        assert_eq!(manifest, PluginManifest::new("legacy.plugin", "1.0.0"));
        let activation: PluginActivation = toml::from_str("enabled = false\norder = 7\n").unwrap();
        assert!(!activation.enabled);
        assert_eq!(activation.order, 7);
        assert!(activation.grants.is_empty());
        assert_eq!(activation.settings, json!({}));
        assert_eq!(serde_json::to_value(PluginState::Active).unwrap(), "active");
    }

    #[test]
    fn unknown_activation_fields_are_rejected() {
        assert!(toml::from_str::<PluginActivation>("permission = 'everything'").is_err());
    }

    #[test]
    fn category_round_trips_without_granting_authority() {
        let mut manifest = PluginManifest::new("phoenix.tools.demo", "1.0.0");
        manifest.category = Some(PluginCategory::new("tools", "demo"));
        let decoded: PluginManifest =
            serde_json::from_value(serde_json::to_value(&manifest).unwrap()).unwrap();
        assert_eq!(decoded, manifest);
        assert!(decoded.requested_permissions.is_empty());
    }
}
