use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ShortTermKind;
use super::store::ShortTermStore;

/// Registers the Short-term memory memory type as a plugin.
pub struct ShortTermPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ShortTermPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ShortTermPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ShortTermKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Short-term memory Memory")
            .with_description("Recent conversation, current-session decisions, transient prefs.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ShortTermKind, ShortTermStore>(Arc::new(ShortTermStore::new(self.backend)));
    }
}
