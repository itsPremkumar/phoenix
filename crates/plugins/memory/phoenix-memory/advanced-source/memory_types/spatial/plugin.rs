use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::SpatialKind;
use super::store::SpatialStore;

/// Registers the Spatial memory memory type as a plugin.
pub struct SpatialPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl SpatialPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for SpatialPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(SpatialKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Spatial memory Memory")
            .with_description("File / directory / repo topology.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<SpatialKind, SpatialStore>(Arc::new(SpatialStore::new(self.backend)));
    }
}
