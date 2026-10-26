use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ProspectiveKind;
use super::store::ProspectiveStore;

/// Registers the Prospective memory memory type as a plugin.
pub struct ProspectivePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ProspectivePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ProspectivePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ProspectiveKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Prospective memory Memory")
            .with_description("Future intentions, reminders, scheduled follow-ups.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ProspectiveKind, ProspectiveStore>(Arc::new(ProspectiveStore::new(self.backend)));
    }
}
