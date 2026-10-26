use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::EpisodicKind;
use super::store::EpisodicStore;

/// Registers the Episodic memory memory type as a plugin.
pub struct EpisodicPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl EpisodicPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for EpisodicPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(EpisodicKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Episodic memory Memory")
            .with_description("What happened when: events, sequences, outcomes, lessons.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<EpisodicKind, EpisodicStore>(Arc::new(EpisodicStore::new(self.backend)));
    }
}
