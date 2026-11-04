use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::ProceduralKind;
use super::store::ProceduralStore;

/// Registers the Procedural memory memory type as a plugin.
pub struct ProceduralPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ProceduralPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for ProceduralPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(ProceduralKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Procedural memory Memory")
            .with_description("How-to: skills, workflows, tool-use strategies.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<ProceduralKind, ProceduralStore>(Arc::new(ProceduralStore::new(self.backend)));
    }
}
