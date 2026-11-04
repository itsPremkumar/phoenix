use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ProjectKind;
use super::store::ProjectStore;

/// Registers the Project memory memory type as a plugin.
pub struct ProjectPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ProjectPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ProjectPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ProjectKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Project memory Memory")
            .with_description("Architecture, decisions, bugs, build/test history.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ProjectKind, ProjectStore>(Arc::new(ProjectStore::new(self.backend)));
    }
}
