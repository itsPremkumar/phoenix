use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::WorkingKind;
use super::store::WorkingStore;

/// Registers the Working memory memory type as a plugin.
pub struct WorkingPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl WorkingPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for WorkingPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(WorkingKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Working memory Memory")
            .with_description("Current prompt, scratchpad, active tool state for the turn.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<WorkingKind, WorkingStore>(Arc::new(WorkingStore::new(self.backend)));
    }
}
