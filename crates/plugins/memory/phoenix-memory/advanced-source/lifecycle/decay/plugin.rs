use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::lifecycle::decay::DecayProcess;

pub struct DecayPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl DecayPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for DecayPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("lifecycle.decay", env!("CARGO_PKG_VERSION"))
            .with_name("Decay Process")
            .with_capability(cap::LIFECYCLE_DECAY)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_lifecycle(Arc::new(DecayProcess::new(self.backend)));
    }
}
