use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Key–value / slot representation capability.
pub struct KeyValuePlugin;

impl MemoryPlugin for KeyValuePlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.key_value", env!("CARGO_PKG_VERSION"))
            .with_name("Key–value / slot Representation")
            .with_description("Scratchpad, named slots, parameter stores.")
            .with_capability("representation.key_value")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
