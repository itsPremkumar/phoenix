use std::{
    any::TypeId,
    sync::{Arc, RwLock},
};

use tokio_util::sync::CancellationToken;

use crate::scope::PluginScope;
use crate::{
    Cleanup, ContextBackend, ErasedService, PhoenixTool, PluginError, PluginKernel, PluginTask,
    RouteStore, ServiceStore, ToolStore,
};

pub(crate) struct ScopedContext {
    pub owner: String,
    pub scope: Arc<PluginScope>,
    pub services: Arc<RwLock<ServiceStore>>,
    pub tools: Arc<RwLock<ToolStore>>,
    pub routes: Arc<RwLock<RouteStore>>,
    pub kernel: PluginKernel,
}

impl ContextBackend for ScopedContext {
    fn register_service(
        &self,
        name: String,
        type_id: TypeId,
        value: ErasedService,
    ) -> Result<(), PluginError> {
        let mut value = Some(value);
        let result = self.scope.with_active(|| {
            let mut store = self
                .services
                .write()
                .unwrap_or_else(|error| error.into_inner());
            let key = (name.clone(), type_id);
            if let Some((owner, _)) = store.values.get(&key) {
                return Err(PluginError::DuplicateService {
                    service: name,
                    owner: owner.clone(),
                });
            }
            if let Some(value) = value.take() {
                store.values.insert(key, (self.owner.clone(), value));
            }
            Ok(())
        });
        drop(value);
        result
    }

    fn register_tool(
        &self,
        tool: Arc<dyn PhoenixTool>,
        spec: phoenix_core::ToolSpec,
    ) -> Result<(), PluginError> {
        let mut tool = Some(tool);
        let result = self.scope.with_active(|| {
            let mut tools = self
                .tools
                .write()
                .unwrap_or_else(|error| error.into_inner());
            if tools.contains_key(&spec.name) {
                return Err(PluginError::DuplicateTool(spec.name));
            }
            if let Some(tool) = tool.take() {
                tools.insert(spec.name, (self.owner.clone(), tool));
            }
            Ok(())
        });
        drop(tool);
        result
    }

    fn service(&self, name: &str, type_id: TypeId) -> Result<ErasedService, PluginError> {
        self.scope.with_readable(|| {
            let store = self
                .services
                .read()
                .unwrap_or_else(|error| error.into_inner());
            if let Some((_, value)) = store.values.get(&(name.into(), type_id)) {
                return Ok(value.clone());
            }
            Err(
                if store
                    .values
                    .keys()
                    .any(|(registered, _)| registered == name)
                {
                    PluginError::ServiceTypeMismatch {
                        service: name.into(),
                    }
                } else {
                    PluginError::MissingService {
                        service: name.into(),
                    }
                },
            )
        })
    }

    fn tool_names(&self) -> Vec<String> {
        let mut names = self
            .tools
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    fn register_route(
        &self,
        contribution: crate::ApiRouteContribution,
    ) -> Result<(), PluginError> {
        let mut contribution = Some(contribution);
        let result = self.scope.with_active(|| {
            let mut routes = self
                .routes
                .write()
                .unwrap_or_else(|error| error.into_inner());
            let contribution = contribution.take().expect("route contribution taken once");
            // One route surface per plugin identity and per namespace keeps the mount plan
            // unambiguous: the API host can never pick between two owners for one surface.
            if let Some(existing) = routes
                .iter()
                .find(|existing| existing.plugin_id() == contribution.plugin_id())
            {
                return Err(PluginError::DuplicateService {
                    service: format!("route surface {}", existing.namespace()),
                    owner: existing.plugin_id().to_owned(),
                });
            }
            if let Some(existing) = routes
                .iter()
                .find(|existing| existing.namespace() == contribution.namespace())
            {
                return Err(PluginError::DuplicateService {
                    service: existing.namespace().to_owned(),
                    owner: existing.plugin_id().to_owned(),
                });
            }
            routes.push(contribution);
            Ok(())
        });
        drop(contribution);
        result
    }

    fn cancellation(&self) -> CancellationToken {
        self.scope.cancellation()
    }
    fn kernel(&self) -> Option<PluginKernel> {
        Some(self.kernel.clone())
    }
    fn on_shutdown(&self, cleanup: Cleanup) -> Result<(), PluginError> {
        self.scope.on_shutdown(cleanup)
    }
    fn spawn_task(&self, task: PluginTask) -> Result<(), PluginError> {
        self.scope.spawn_task(task)
    }
}

/// If mount is cancelled, prevent further registration and remove its partial view.
/// The host retains the pending instance for explicit awaited shutdown.
pub(crate) struct ActivationGuard {
    pub context: Arc<ScopedContext>,
    pub armed: bool,
}

impl Drop for ActivationGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.context.scope.abort_tasks();
        remove_registrations(
            &self.context.owner,
            &self.context.services,
            &self.context.tools,
            &self.context.routes,
        );
    }
}

pub(crate) fn remove_registrations(
    owner: &str,
    services: &RwLock<ServiceStore>,
    tools: &RwLock<ToolStore>,
    routes: &RwLock<RouteStore>,
) {
    let removed_services = {
        let mut store = services.write().unwrap_or_else(|error| error.into_inner());
        let keys = store
            .values
            .iter()
            .filter(|(_, (registered_by, _))| registered_by == owner)
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        keys.into_iter()
            .filter_map(|key| store.values.remove(&key))
            .collect::<Vec<_>>()
    };
    drop(removed_services);
    let removed_tools = {
        let mut store = tools.write().unwrap_or_else(|error| error.into_inner());
        let keys = store
            .iter()
            .filter(|(_, (registered_by, _))| registered_by == owner)
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        keys.into_iter()
            .filter_map(|key| store.remove(&key))
            .collect::<Vec<_>>()
    };
    drop(removed_tools);
    // Route contributions are reversed with the same ownership rule as services and tools:
    // a plugin that did not finish activating leaves no surface behind.
    let mut surfaces = routes.write().unwrap_or_else(|error| error.into_inner());
    surfaces.retain(|contribution| contribution.plugin_id() != owner);
}
