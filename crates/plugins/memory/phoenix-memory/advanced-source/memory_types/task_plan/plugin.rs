use std::sync::Arc;

use crate::backends::surrealdb::SurrealDbBackend;
use crate::core::MemoryPlugin;
use crate::plugin::{ memory_capability, PluginManifest, PluginRegistry };
use super::model::TaskPlanKind;
use super::store::TaskPlanStore;

/// Registers the Task / plan memory memory type as a plugin.
pub struct TaskPlanPlugin {
    backend: Arc<SurrealDbBackend>,
}

impl TaskPlanPlugin {
    pub fn new(backend: Arc<SurrealDbBackend>) -> Self { Self { backend } }
}

impl MemoryPlugin for TaskPlanPlugin {
    fn manifest(&self) -> PluginManifest {
        let cap = memory_capability(TaskPlanKind::kind().as_str());
        PluginManifest::new(&cap, env!("CARGO_PKG_VERSION"))
            .with_name("Task / plan memory Memory")
            .with_description("Steps, dependencies, status, unfinished work.")
            .with_capability(&cap)
    }

    fn register(self, registry: &mut PluginRegistry) {
        registry.register_store::<TaskPlanKind, TaskPlanStore>(Arc::new(TaskPlanStore::new(self.backend)));
    }
}
