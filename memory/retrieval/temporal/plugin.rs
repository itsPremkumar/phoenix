use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::retrieval::temporal::TemporalRetriever;

pub struct TemporalPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl TemporalPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for TemporalPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("retrieval.temporal", env!("CARGO_PKG_VERSION"))
            .with_name("Temporal Retriever")
            .with_capability(cap::RETRIEVAL_TEMPORAL)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_retriever(Arc::new(TemporalRetriever::new(self.backend)));
    }
}
