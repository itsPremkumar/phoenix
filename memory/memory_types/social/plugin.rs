use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::SocialKind;
use super::store::SocialStore;

/// Registers the Social memory memory type as a plugin.
pub struct SocialPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl SocialPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for SocialPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(SocialKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Social memory Memory")
            .with_description("Agent roles, handoffs, team decisions, comms.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<SocialKind, SocialStore>(Arc::new(SocialStore::new(self.backend)));
    }
}
