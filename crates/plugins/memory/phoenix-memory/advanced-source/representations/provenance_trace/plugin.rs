use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Provenance / trace representation capability.
pub struct ProvenanceTracePlugin;

impl MemoryPlugin for ProvenanceTracePlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.provenance_trace", env!("CARGO_PKG_VERSION"))
            .with_name("Provenance / trace Representation")
            .with_description("Source spans, lineage, audit + recall traces.")
            .with_capability("representation.provenance_trace")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
