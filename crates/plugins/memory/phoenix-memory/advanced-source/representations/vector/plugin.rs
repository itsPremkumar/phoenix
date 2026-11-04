use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Vector / embedding representation capability.
pub struct VectorPlugin;

impl MemoryPlugin for VectorPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.vector", env!("CARGO_PKG_VERSION"))
            .with_name("Vector / embedding Representation")
            .with_description("Dense embeddings + ANN (HNSW/DISKANN) for similarity.")
            .with_capability("representation.vector")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
