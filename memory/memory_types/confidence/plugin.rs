use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ConfidenceKind;
use super::store::ConfidenceStore;

/// Registers the Confidence memory memory type as a plugin.
pub struct ConfidencePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ConfidencePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ConfidencePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ConfidenceKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Confidence memory Memory")
            .with_description("Source reliability, conflicts, calibration.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ConfidenceKind, ConfidenceStore>(Arc::new(ConfidenceStore::new(self.backend)));
    }
}
