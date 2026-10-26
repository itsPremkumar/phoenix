use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::NegativeKind;
use super::store::NegativeStore;

/// Registers the Negative memory memory type as a plugin.
pub struct NegativePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl NegativePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for NegativePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(NegativeKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Negative memory Memory")
            .with_description("Failed approaches, unsafe commands, do-NOT-reuse.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<NegativeKind, NegativeStore>(Arc::new(NegativeStore::new(self.backend)));
    }
}
