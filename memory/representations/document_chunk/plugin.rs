use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Document / chunk (RAG) representation capability.
pub struct DocumentChunkPlugin;

impl MemoryPlugin for DocumentChunkPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.document_chunk", env!("CARGO_PKG_VERSION"))
            .with_name("Document / chunk (RAG) Representation")
            .with_description("Passages and retrieved context windows.")
            .with_capability("representation.document_chunk")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
