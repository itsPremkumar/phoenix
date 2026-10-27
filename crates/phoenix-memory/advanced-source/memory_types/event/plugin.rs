use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::EventKind;
use super::store::EventStore;

/// Registers the Event memory memory type as a plugin.
pub struct EventPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl EventPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for EventPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(EventKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Event memory Memory")
            .with_description("Discrete occurrences / log-style records.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<EventKind, EventStore>(Arc::new(EventStore::new(self.backend)));
    }
}
