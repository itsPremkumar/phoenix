use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::retrieval::vector_hnsw::VectorHnswRetriever;

pub struct VectorHnswPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl VectorHnswPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for VectorHnswPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("retrieval.vector_hnsw", env!("CARGO_PKG_VERSION"))
            .with_name("Vector HNSW Retriever")
            .with_capability(cap::RETRIEVAL_VECTOR)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_retriever(Arc::new(VectorHnswRetriever::new(self.backend)));
    }
}
