use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ReflectiveKind;
use super::store::ReflectiveStore;

/// Registers the Reflective memory memory type as a plugin.
pub struct ReflectivePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ReflectivePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ReflectivePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ReflectiveKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Reflective memory Memory")
            .with_description("Lessons learned, mistakes, strategy changes.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ReflectiveKind, ReflectiveStore>(Arc::new(ReflectiveStore::new(self.backend)));
    }
}
