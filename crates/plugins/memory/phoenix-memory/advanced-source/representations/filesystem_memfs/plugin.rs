use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the File / MemFS representation capability.
pub struct FilesystemMemfsPlugin;

impl MemoryPlugin for FilesystemMemfsPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.filesystem_memfs", env!("CARGO_PKG_VERSION"))
            .with_name("File / MemFS Representation")
            .with_description("Memory-as-files with hierarchy + git history.")
            .with_capability("representation.filesystem_memfs")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
