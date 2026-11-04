use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::DeclarativeKind;
use super::store::DeclarativeStore;

/// Registers the Declarative memory memory type as a plugin.
pub struct DeclarativePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl DeclarativePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for DeclarativePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(DeclarativeKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Declarative memory Memory")
            .with_description("Explicitly stated knowledge (told, not inferred).")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<DeclarativeKind, DeclarativeStore>(Arc::new(DeclarativeStore::new(self.backend)));
    }
}
