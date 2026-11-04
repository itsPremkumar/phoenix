use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Graph / relational representation capability.
pub struct GraphPlugin;

impl MemoryPlugin for GraphPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.graph", env!("CARGO_PKG_VERSION"))
            .with_name("Graph / relational Representation")
            .with_description("Knowledge graph, typed edges, multi-hop traversal.")
            .with_capability("representation.graph")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
