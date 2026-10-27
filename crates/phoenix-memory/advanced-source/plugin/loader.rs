use crate::plugin::PluginRegistry;
use crate::core::MemoryPlugin;

/// Static plugin loader.
///
/// In this project plugins are compiled in (no dynamic library loading) for
/// safety and offline operation. A loader simply registers each plugin into the
/// shared registry. The registry is open, so external engines could be added
/// later behind the same `MemoryPlugin` contract.
pub struct PluginLoader;

impl PluginLoader {
    /// Register a single plugin.
    pub fn load(registry: &mut PluginRegistry, plugin: impl MemoryPlugin) {
        plugin.register(registry);
    }

    /// Register many plugins at once (order-independent; capabilities resolve lazily).
    pub fn load_all(registry: &mut PluginRegistry, plugins: Vec<Box<dyn MemoryPlugin>>) {
        for p in plugins {
            p.register(registry);
        }
    }
}
