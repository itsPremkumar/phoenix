use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::SummaryKind;
use super::store::SummaryStore;

/// Registers the Summary memory memory type as a plugin.
pub struct SummaryPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl SummaryPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for SummaryPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(SummaryKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Summary memory Memory")
            .with_description("Compressed / abstracted context and digests.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<SummaryKind, SummaryStore>(Arc::new(SummaryStore::new(self.backend)));
    }
}
