use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Cache representation capability.
pub struct CachePlugin;

impl MemoryPlugin for CachePlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.cache", env!("CARGO_PKG_VERSION"))
            .with_name("Cache Representation")
            .with_description("Semantic / response cache, KV result cache.")
            .with_capability("representation.cache")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
