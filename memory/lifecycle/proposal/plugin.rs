use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{cap, PluginManifest, PluginRegistry};
use crate::lifecycle::proposal::ProposalProcess;

pub struct ProposalPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl ProposalPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self {
        Self { backend }
    }
}

impl MemoryPlugin for ProposalPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("lifecycle.proposal", env!("CARGO_PKG_VERSION"))
            .with_name("Proposal Review Process")
            .with_capability(cap::LIFECYCLE_PROPOSAL)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_lifecycle(Arc::new(ProposalProcess::new(self.backend)));
    }
}
