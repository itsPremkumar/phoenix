use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Tri-temporal representation capability.
pub struct TriTemporalPlugin;

impl MemoryPlugin for TriTemporalPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.tri_temporal", env!("CARGO_PKG_VERSION"))
            .with_name("Tri-temporal Representation")
            .with_description("observed_at / known_at / valid_from–valid_to.")
            .with_capability("representation.tri_temporal")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
