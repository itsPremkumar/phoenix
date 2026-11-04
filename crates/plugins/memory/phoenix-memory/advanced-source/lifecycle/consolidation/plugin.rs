use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::lifecycle::consolidation::ConsolidationProcess;

pub struct ConsolidationPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ConsolidationPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for ConsolidationPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("lifecycle.consolidation", env!("CARGO_PKG_VERSION"))
            .with_name("Consolidation / Dreaming")
            .with_capability(cap::LIFECYCLE_CONSOLIDATION)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_lifecycle(Arc::new(ConsolidationProcess::new(self.backend)));
    }
}
