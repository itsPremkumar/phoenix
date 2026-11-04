use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::retrieval::hybrid_rrf::HybridRrfRetriever;

pub struct HybridRrfPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl HybridRrfPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for HybridRrfPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("retrieval.hybrid_rrf", env!("CARGO_PKG_VERSION"))
            .with_name("Hybrid RRF Retriever")
            .with_capability(cap::RETRIEVAL_HYBRID)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_retriever(Arc::new(HybridRrfRetriever::new(self.backend)));
    }
}
