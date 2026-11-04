use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ConversationalKind;
use super::store::ConversationalStore;

/// Registers the Conversational memory memory type as a plugin.
pub struct ConversationalPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ConversationalPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ConversationalPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ConversationalKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Conversational memory Memory")
            .with_description("Dialogue turns and chat history.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ConversationalKind, ConversationalStore>(Arc::new(ConversationalStore::new(self.backend)));
    }
}
