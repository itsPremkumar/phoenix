use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::PreferenceKind;
use super::store::PreferenceStore;

/// Registers the Preference memory memory type as a plugin.
pub struct PreferencePlugin {
    backend: Arc<SurrealDbBackend>,
}

impl PreferencePlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for PreferencePlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(PreferenceKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Preference memory Memory")
            .with_description("User likes/dislikes, style, consent settings.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<PreferenceKind, PreferenceStore>(Arc::new(PreferenceStore::new(self.backend)));
    }
}
