use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::SharedKind;
use super::store::SharedStore;

/// Registers the Shared memory memory type as a plugin.
pub struct SharedPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl SharedPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for SharedPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(SharedKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Shared memory Memory")
            .with_description("Swarm / team / multi-agent common store.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<SharedKind, SharedStore>(Arc::new(SharedStore::new(self.backend)));
    }
}
