use std::{
    any::{Any, TypeId},
    collections::{BTreeSet, HashMap},
    marker::PhantomData,
    sync::{Arc, Mutex},
};

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{
    Cleanup, EffectDisposer, EffectId, EffectKind, PhoenixTool, PluginActivation, PluginError,
    PluginKernel, PluginTask,
};

pub type ErasedService = Arc<dyn Any + Send + Sync>;

pub trait ContextBackend: Send + Sync {
    /// Registers a service value under `name` and its erased type.
    ///
    /// # Errors
    ///
    /// Returns an error when the service is already registered or the host
    /// rejects the registration.
    fn register_service(
        &self,
        name: String,
        type_id: TypeId,
        value: ErasedService,
    ) -> Result<(), PluginError>;
    /// # Errors
    ///
    /// Returns an error when a tool with the same name is already registered
    /// or the host rejects the registration.
    fn register_tool(
        &self,
        tool: Arc<dyn PhoenixTool>,
        spec: phoenix_core::ToolSpec,
    ) -> Result<(), PluginError>;
    /// # Errors
    ///
    /// Returns an error when the service is missing or stored under a
    /// different type.
    fn service(&self, name: &str, type_id: TypeId) -> Result<ErasedService, PluginError>;
    fn tool_names(&self) -> Vec<String>;
    fn cancellation(&self) -> CancellationToken;

    fn kernel(&self) -> Option<PluginKernel> {
        None
    }

    /// # Errors
    ///
    /// Returns an error when the host does not supervise cleanup.
    fn on_shutdown(&self, _cleanup: Cleanup) -> Result<(), PluginError> {
        Err(PluginError::InvalidManifest(
            "this context does not supervise cleanup".into(),
        ))
    }

    /// # Errors
    ///
    /// Returns an error when the host does not supervise tasks.
    fn spawn_task(&self, _task: PluginTask) -> Result<(), PluginError> {
        Err(PluginError::InvalidManifest(
            "this context does not supervise tasks".into(),
        ))
    }

    /// # Errors
    ///
    /// Returns an error when the host does not supervise API route contributions.
    fn register_route(
        &self,
        _contribution: crate::routes::ApiRouteContribution,
    ) -> Result<(), PluginError> {
        Err(PluginError::InvalidManifest(
            "this context does not supervise API route contributions".into(),
        ))
    }
}

#[derive(Debug)]
pub struct ServiceKey<T> {
    name: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> ServiceKey<T> {
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            marker: PhantomData,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }
}

#[derive(Clone)]
pub struct PluginContext {
    owner: String,
    activation: Arc<PluginActivation>,
    backend: Arc<dyn ContextBackend>,
}

impl std::fmt::Debug for PluginContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginContext")
            .field("owner", &self.owner)
            .field("activation", &self.activation)
            .finish_non_exhaustive()
    }
}

impl PluginContext {
    pub fn from_backend(
        owner: impl Into<String>,
        activation: PluginActivation,
        backend: Arc<dyn ContextBackend>,
    ) -> Self {
        Self {
            owner: owner.into(),
            activation: Arc::new(activation),
            backend,
        }
    }

    #[must_use]
    pub fn plugin_id(&self) -> &str {
        &self.owner
    }

    #[must_use]
    pub fn has_permission(&self, permission: &str) -> bool {
        self.activation.grants.contains(permission)
    }

    #[must_use]
    pub fn settings(&self) -> &Value {
        &self.activation.settings
    }

    #[must_use]
    pub fn cancellation(&self) -> CancellationToken {
        self.backend.cancellation()
    }

    #[must_use]
    pub fn kernel(&self) -> Option<PluginKernel> {
        self.backend.kernel()
    }

    /// # Errors
    ///
    /// Returns an error when the host provides no reversible-effect kernel.
    pub fn require_kernel(&self) -> Result<PluginKernel, PluginError> {
        self.kernel().ok_or_else(|| {
            PluginError::Kernel(format!(
                "the host for `{}` provides no reversible-effect kernel",
                self.owner
            ))
        })
    }

    /// # Errors
    ///
    /// Returns an error when no kernel is available or the effect cannot be
    /// recorded.
    pub fn record_effect(
        &self,
        kind: EffectKind,
        label: impl Into<String>,
        disposer: Option<EffectDisposer>,
    ) -> Result<EffectId, PluginError> {
        self.require_kernel()?
            .effects
            .record(&self.owner, kind, label, disposer)
    }

    /// # Errors
    ///
    /// Returns an error when the plugin lacks `services.register`, the name is
    /// invalid, or the backend rejects the registration.
    pub fn register_service<T: Any + Send + Sync>(
        &self,
        name: impl Into<String>,
        service: Arc<T>,
    ) -> Result<(), PluginError> {
        self.require_permission("services.register")?;
        let name = name.into();
        crate::validate_service_name(&name)?;
        self.backend
            .register_service(name, TypeId::of::<T>(), service)
    }

    /// # Errors
    ///
    /// Returns an error when the key's service cannot be registered.
    pub fn register_service_key<T: Any + Send + Sync>(
        &self,
        key: &ServiceKey<T>,
        service: Arc<T>,
    ) -> Result<(), PluginError> {
        self.register_service(key.name(), service)
    }

    /// # Errors
    ///
    /// Returns an error when the plugin lacks `tools.register`, the spec is
    /// invalid, the tool claims another owner, or the backend rejects it.
    pub fn register_tool(&self, tool: Arc<dyn PhoenixTool>) -> Result<(), PluginError> {
        self.require_permission("tools.register")?;
        let spec = tool.spec();
        crate::validate_tool_spec(&spec)?;
        if tool.plugin_id() != self.owner {
            return Err(PluginError::InvalidManifest(format!(
                "tool `{}` claims owner `{}` but was registered by `{}`",
                spec.name,
                tool.plugin_id(),
                self.owner,
            )));
        }
        self.backend.register_tool(tool, spec)
    }

    /// # Errors
    ///
    /// Returns an error when the plugin lacks the route permission, the route
    /// description is invalid, or the backend rejects it.
    pub fn register_route<T: Any + Send + Sync>(
        &self,
        namespace: impl Into<String>,
        router: T,
    ) -> Result<(), PluginError> {
        self.describe_route(namespace, router, false)
    }

    /// # Errors
    ///
    /// Returns an error when the plugin lacks the route permission, the route
    /// description is invalid, or the backend rejects it.
    pub fn register_required_route<T: Any + Send + Sync>(
        &self,
        namespace: impl Into<String>,
        router: T,
    ) -> Result<(), PluginError> {
        self.describe_route(namespace, router, true)
    }

    /// # Errors
    ///
    /// Returns an error when the route description is invalid or the backend
    /// rejects the contribution.
    fn describe_route<T: Any + Send + Sync>(
        &self,
        namespace: impl Into<String>,
        router: T,
        required: bool,
    ) -> Result<(), PluginError> {
        self.require_permission(crate::routes::ROUTES_REGISTER_PERMISSION)?;
        let contribution = crate::routes::ApiRouteContribution::describe(
            self.owner.clone(),
            namespace,
            router,
            required,
        )
        .map_err(PluginError::InvalidManifest)?;
        self.backend.register_route(contribution)
    }

    /// # Errors
    ///
    /// Returns an error when the plugin may not access the service, the
    /// service is missing, or its stored type does not match.
    pub fn service<T: Any + Send + Sync>(&self, name: &str) -> Result<Arc<T>, PluginError> {
        if !self.activation.accessible_services.contains(name) {
            return Err(PluginError::ServiceAccessDenied {
                plugin: self.owner.clone(),
                service: name.into(),
            });
        }
        Arc::downcast::<T>(self.backend.service(name, TypeId::of::<T>())?).map_err(|_| {
            PluginError::ServiceTypeMismatch {
                service: name.into(),
            }
        })
    }

    /// # Errors
    ///
    /// Returns an error when the key's service cannot be resolved.
    pub fn service_key<T: Any + Send + Sync>(
        &self,
        key: &ServiceKey<T>,
    ) -> Result<Arc<T>, PluginError> {
        self.service(key.name())
    }

    /// # Errors
    ///
    /// Returns an error when the backend cannot supervise the cleanup future.
    pub fn on_shutdown<F>(&self, cleanup: F) -> Result<(), PluginError>
    where
        F: std::future::Future<Output = Result<(), String>> + Send + 'static,
    {
        self.backend.on_shutdown(Box::pin(cleanup))
    }

    /// # Errors
    ///
    /// Returns an error when the plugin lacks `tasks.spawn` or the host cannot
    /// supervise the task.
    pub fn spawn_task<F>(&self, task: F) -> Result<(), PluginError>
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.require_permission("tasks.spawn")?;
        self.backend.spawn_task(Box::pin(task))
    }

    #[doc(hidden)]
    #[must_use]
    pub fn tool_names(&self) -> Vec<String> {
        self.backend.tool_names()
    }

    #[doc(hidden)]
    pub fn for_test(owner: impl Into<String>, grants: BTreeSet<String>) -> Self {
        let owner = owner.into();
        Self::from_backend(
            owner.clone(),
            PluginActivation {
                grants,
                ..Default::default()
            },
            Arc::new(TestBackend {
                owner,
                ..Default::default()
            }),
        )
    }

    fn require_permission(&self, permission: &str) -> Result<(), PluginError> {
        if self.has_permission(permission) {
            Ok(())
        } else {
            Err(PluginError::PermissionDenied {
                plugin: self.owner.clone(),
                permission: permission.into(),
            })
        }
    }
}

#[derive(Default)]
struct TestBackend {
    owner: String,
    services: Mutex<HashMap<(String, TypeId), ErasedService>>,
    tools: Mutex<HashMap<String, Arc<dyn PhoenixTool>>>,
    cancellation: CancellationToken,
    kernel: Option<PluginKernel>,
}

impl ContextBackend for TestBackend {
    fn register_service(
        &self,
        name: String,
        type_id: TypeId,
        value: ErasedService,
    ) -> Result<(), PluginError> {
        let mut services = self
            .services
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (name.clone(), type_id);
        if services.contains_key(&key) {
            return Err(PluginError::DuplicateService {
                service: name,
                owner: self.owner.clone(),
            });
        }
        services.insert(key, value);
        Ok(())
    }

    fn register_tool(
        &self,
        tool: Arc<dyn PhoenixTool>,
        spec: phoenix_core::ToolSpec,
    ) -> Result<(), PluginError> {
        let name = spec.name;
        let mut tools = self
            .tools
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if tools.contains_key(&name) {
            return Err(PluginError::DuplicateTool(name));
        }
        tools.insert(name, tool);
        Ok(())
    }

    fn service(&self, name: &str, type_id: TypeId) -> Result<ErasedService, PluginError> {
        let services = self
            .services
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(value) = services.get(&(name.into(), type_id)) {
            return Ok(value.clone());
        }
        Err(
            if services.keys().any(|(registered, _)| registered == name) {
                PluginError::ServiceTypeMismatch {
                    service: name.into(),
                }
            } else {
                PluginError::MissingService {
                    service: name.into(),
                }
            },
        )
    }

    fn tool_names(&self) -> Vec<String> {
        let mut names = self
            .tools
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    fn cancellation(&self) -> CancellationToken {
        self.cancellation.clone()
    }

    fn kernel(&self) -> Option<PluginKernel> {
        self.kernel.clone()
    }
}
