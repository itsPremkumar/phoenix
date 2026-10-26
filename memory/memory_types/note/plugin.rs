use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::NoteKind;
use super::store::NoteStore;

/// Registers the Note / scratch memory memory type as a plugin.
pub struct NotePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl NotePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for NotePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(NoteKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Note / scratch memory Memory")
            .with_description("Free-form jottings, temporary hypotheses.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<NoteKind, NoteStore>(Arc::new(NoteStore::new(self.backend)));
    }
}
