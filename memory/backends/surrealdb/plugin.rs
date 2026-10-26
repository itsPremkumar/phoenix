use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::{MemoryPlugin, PluginBackend};
use crate::plugin::{cap, PluginManifest, PluginRegistry};

/// Plugin that registers the SurrealDB backend (the only backend in the project).
pub struct SurrealDbPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl SurrealDbPlugin {
    pub fn new(backend: SurrealDbBackend) -> Self {
        Self {
            backend: Arc::new(backend),
        }
    }

    pub fn backend(&self) -> Arc<SurrealDbBackend> {
        self.backend.clone()
    }
}

impl MemoryPlugin for SurrealDbPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("storage.surrealdb", env!("CARGO_PKG_VERSION"))
            .with_name("SurrealDB Memory Backend")
            .with_description("Embedded SurrealDB store: graph + vector + temporal + lexical + traces.")
            .with_capability(cap::STORAGE_SURREALDB)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_backend(self.backend.clone() as Arc<dyn PluginBackend>);
    }
}
