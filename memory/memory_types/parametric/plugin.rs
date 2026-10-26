use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ParametricKind;
use super::store::ParametricStore;

/// Registers the Parametric memory memory type as a plugin.
pub struct ParametricPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ParametricPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ParametricPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ParametricKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Parametric memory Memory")
            .with_description("Model IDs, adapter versions, tool config.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ParametricKind, ParametricStore>(Arc::new(ParametricStore::new(self.backend)));
    }
}
