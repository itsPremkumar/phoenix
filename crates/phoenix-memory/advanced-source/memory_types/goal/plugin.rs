use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::GoalKind;
use super::store::GoalStore;

/// Registers the Goal memory memory type as a plugin.
pub struct GoalPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl GoalPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for GoalPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(GoalKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Goal memory Memory")
            .with_description("Objectives, commitments, plans.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<GoalKind, GoalStore>(Arc::new(GoalStore::new(self.backend)));
    }
}
