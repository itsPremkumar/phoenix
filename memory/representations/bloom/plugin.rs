use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Probabilistic / bloom representation capability.
pub struct BloomPlugin;

impl MemoryPlugin for BloomPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.bloom", env!("CARGO_PKG_VERSION"))
            .with_name("Probabilistic / bloom Representation")
            .with_description("Count-min / bloom for dedup and 'seen before'.")
            .with_capability("representation.bloom")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
