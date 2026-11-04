use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::TemporalKind;
use super::store::TemporalStore;

/// Registers the Temporal memory memory type as a plugin.
pub struct TemporalPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl TemporalPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for TemporalPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(TemporalKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Temporal memory Memory")
            .with_description("Timelines, deadlines, ordering, expiry.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<TemporalKind, TemporalStore>(Arc::new(TemporalStore::new(self.backend)));
    }
}
