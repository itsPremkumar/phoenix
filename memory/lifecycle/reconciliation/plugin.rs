use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::lifecycle::reconciliation::ReconciliationProcess;

pub struct ReconciliationPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ReconciliationPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for ReconciliationPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("lifecycle.reconciliation", env!("CARGO_PKG_VERSION"))
            .with_name("Reconciliation Process")
            .with_capability(cap::LIFECYCLE_RECONCILIATION)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_lifecycle(Arc::new(ReconciliationProcess::new(self.backend)));
    }
}
