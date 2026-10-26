use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::retrieval::lexical_bm25::LexicalBm25Retriever;

/// Registers the lexical/BM25 retriever.
pub struct LexicalBm25Plugin {
    backend: Arc<SurrealDbBackend>,
}

impl LexicalBm25Plugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for LexicalBm25Plugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("retrieval.lexical_bm25", env!("CARGO_PKG_VERSION"))
            .with_name("Lexical BM25 Retriever")
            .with_capability(cap::RETRIEVAL_LEXICAL)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_retriever(Arc::new(LexicalBm25Retriever::new(self.backend)));
    }
}
