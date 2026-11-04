use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::KnowledgeKind;
use super::store::KnowledgeStore;

/// Registers the Knowledge memory memory type as a plugin.
pub struct KnowledgePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl KnowledgePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for KnowledgePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(KnowledgeKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Knowledge memory Memory")
            .with_description("Entities, relationships, documentation.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<KnowledgeKind, KnowledgeStore>(Arc::new(KnowledgeStore::new(self.backend)));
    }
}
