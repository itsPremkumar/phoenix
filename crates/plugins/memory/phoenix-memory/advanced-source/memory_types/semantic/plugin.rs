use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::SemanticKind;
use super::store::SemanticStore;

/// Registers the Semantic memory memory type as a plugin.
pub struct SemanticPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl SemanticPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for SemanticPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(SemanticKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Semantic memory Memory")
            .with_description("General facts, concepts, definitions, world knowledge.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<SemanticKind, SemanticStore>(Arc::new(SemanticStore::new(self.backend)));
    }
}
