use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ExperienceKind;
use super::store::ExperienceStore;

/// Registers the Experience memory memory type as a plugin.
pub struct ExperiencePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ExperiencePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ExperiencePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ExperienceKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Experience memory Memory")
            .with_description("What worked/failed, evidence, replays.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ExperienceKind, ExperienceStore>(Arc::new(ExperienceStore::new(self.backend)));
    }
}
