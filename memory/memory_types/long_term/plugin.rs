use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::LongTermKind;
use super::store::LongTermStore;

/// Registers the Long-term memory memory type as a plugin.
pub struct LongTermPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl LongTermPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for LongTermPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(LongTermKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Long-term memory Memory")
            .with_description("Persistent facts, knowledge, and user instructions.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<LongTermKind, LongTermStore>(Arc::new(LongTermStore::new(self.backend)));
    }
}
