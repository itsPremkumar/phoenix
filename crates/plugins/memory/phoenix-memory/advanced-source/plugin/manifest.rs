use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Declarative description of a plugin.
///
/// Mirrors the "capabilities are granted, never inferred" rule from the Letta
/// layer: a plugin states what it contributes; the registry decides what it may
/// contribute.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// Capability tokens this plugin provides (e.g. `storage.surrealdb`).
    #[serde(default)]
    pub capabilities: BTreeSet<String>,
    /// Plugin ids this plugin must be registered after.
    #[serde(default)]
    pub depends_on: BTreeSet<String>,
}

impl PluginManifest {
    pub fn new(id: &str, version: &str) -> Self {
        let name = id.to_string();
        PluginManifest {
            id: id.to_string(),
            name,
            version: version.to_string(),
            description: String::new(),
            capabilities: BTreeSet::new(),
            depends_on: BTreeSet::new(),
        }
    }

    pub fn with_name(mut self, name: &str) -> Self {
        self.name = name.to_string();
        self
    }

    pub fn with_description(mut self, desc: &str) -> Self {
        self.description = desc.to_string();
        self
    }

    pub fn with_capability(mut self, cap: &str) -> Self {
        self.capabilities.insert(cap.to_string());
        self
    }

    pub fn with_dep(mut self, dep: &str) -> Self {
        self.depends_on.insert(dep.to_string());
        self
    }
}
