use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::retrieval::graph_traversal::GraphTraversalRetriever;

pub struct GraphTraversalPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl GraphTraversalPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for GraphTraversalPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("retrieval.graph_traversal", env!("CARGO_PKG_VERSION"))
            .with_name("Graph Traversal Retriever")
            .with_capability(cap::RETRIEVAL_GRAPH)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_retriever(Arc::new(GraphTraversalRetriever::new(self.backend)));
    }
}
