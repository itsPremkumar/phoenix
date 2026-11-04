use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::BeliefKind;
use super::store::BeliefStore;

/// Registers the Belief memory memory type as a plugin.
pub struct BeliefPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl BeliefPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for BeliefPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(BeliefKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Belief memory Memory")
            .with_description("Current (uncertain) view of world / agent state.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<BeliefKind, BeliefStore>(Arc::new(BeliefStore::new(self.backend)));
    }
}
