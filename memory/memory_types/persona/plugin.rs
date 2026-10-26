use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::PersonaKind;
use super::store::PersonaStore;

/// Registers the Persona / self memory memory type as a plugin.
pub struct PersonaPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl PersonaPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for PersonaPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(PersonaKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Persona / self memory Memory")
            .with_description("Agent identity, role, operating rules (blocks).")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<PersonaKind, PersonaStore>(Arc::new(PersonaStore::new(self.backend)));
    }
}
