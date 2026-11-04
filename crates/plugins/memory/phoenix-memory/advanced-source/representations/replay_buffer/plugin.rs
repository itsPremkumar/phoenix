use crate::core::MemoryPlugin;
use crate::plugin::{ PluginManifest, PluginRegistry };

/// Registers the Episodic replay buffer representation capability.
pub struct ReplayBufferPlugin;

impl MemoryPlugin for ReplayBufferPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("representation.replay_buffer", env!("CARGO_PKG_VERSION"))
            .with_name("Episodic replay buffer Representation")
            .with_description("Trajectories for reflection / fine-tuning.")
            .with_capability("representation.replay_buffer")
    }
    fn register(self, _registry: &mut PluginRegistry) {
        // Representations advertise a capability; they are consumed by backends
        // and memory types rather than holding runtime state here.
    }
}
