use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::lifecycle::forgetting::ForgettingProcess;

pub struct ForgettingPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ForgettingPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for ForgettingPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("lifecycle.forgetting", env!("CARGO_PKG_VERSION"))
            .with_name("Forgetting Process")
            .with_capability(cap::LIFECYCLE_FORGETTING)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_lifecycle(Arc::new(ForgettingProcess::new(self.backend)));
    }
}
