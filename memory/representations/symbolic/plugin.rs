use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Symbolic / structured representation capability.
pub struct SymbolicPlugin;

impl MemoryPlugin for SymbolicPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.symbolic", env!("CARGO_PKG_VERSION"))
            .with_name("Symbolic / structured Representation")
            .with_description("Tables, triples, SQL rows, typed JSON facts.")
            .with_capability("representation.symbolic")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
