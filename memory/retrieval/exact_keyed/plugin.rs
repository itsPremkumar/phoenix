use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::retrieval::exact_keyed::ExactKeyedRetriever;

/// Registers the exact-keyed retriever.
pub struct ExactKeyedPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ExactKeyedPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for ExactKeyedPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("retrieval.exact_keyed", env!("CARGO_PKG_VERSION"))
            .with_name("Exact Keyed Retriever")
            .with_capability(cap::RETRIEVAL_EXACT)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_retriever(Arc::new(ExactKeyedRetriever::new(self.backend)));
    }
}
