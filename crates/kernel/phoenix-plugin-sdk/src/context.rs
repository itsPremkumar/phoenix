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

/// Host implementation boundary. A linked author does not receive the host store.
/// This is an in-process contract, not a security sandbox or native-library ABI.
pub trait ContextBackend: Send + Sync {
    fn register_service(
        &self,
        name: String,
        type_id: TypeId,
        value: ErasedService,
    ) -> Result<(), PluginError>;
    fn register_tool(
        &self,
        tool: Arc<dyn PhoenixTool>,
        spec: phoenix_core::ToolSpec,
    ) -> Result<(), PluginError>;
    fn service(&self, name: &str, type_id: TypeId) -> Result<ErasedService, PluginError>;
    fn tool_names(&self) -> Vec<String>;
    fn cancellation(&self) -> CancellationToken;

    /// The host's reversible-effect, event and seam kernel, when the host owns one.
    ///
    /// A context assembled by hand for a unit test may have no kernel. A linked plugin must
    /// treat that as "this host cannot supervise my registrations" rather than as an empty
    /// kernel it can quietly skip.
    fn kernel(&self) -> Option<PluginKernel> {
        None
    }

    fn on_shutdown(&self, _cleanup: Cleanup) -> Result<(), PluginError> {
        Err(PluginError::InvalidManifest(
            "this context does not supervise cleanup".into(),
        ))
    }

    fn spawn_task(&self, _task: PluginTask) -> Result<(), PluginError> {
        Err(PluginError::InvalidManifest(
            "this context does not supervise tasks".into(),
        ))
    }

    /// Accept one plugin API route contribution (`api.routes` seam).
    ///
    /// Hosts without an HTTP surface reject the contribution, exactly like they reject
    /// unsupervised tasks; a plugin contributes routes only where the host can mount them.
    fn register_route(
        &self,
        _contribution: crate::routes::ApiRouteContribution,
    ) -> Result<(), PluginError> {
        Err(PluginError::InvalidManifest(
            "this context does not supervise API route contributions".into(),
        ))
    }
}

/// Typed identity for a linked service. Type erasure stays inside the backend.
#[derive(Debug)]
pub struct ServiceKey<T> {
    name: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> ServiceKey<T> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            marker: PhantomData,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }
}

/// Owned registration access with explicit operator grants and service visibility.
#[derive(Clone)]
pub struct PluginContext {
    owner: String,
    activation: Arc<PluginActivation>,
    backend: Arc<dyn ContextBackend>,
}

impl PluginContext {
    /// Host/test construction only; no serialized request can construct a context.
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

    pub fn plugin_id(&self) -> &str {
        &self.owner
    }

    pub fn has_permission(&self, permission: &str) -> bool {
        self.activation.grants.contains(permission)
    }

    pub fn settings(&self) -> &Value {
        &self.activation.settings
    }

    pub fn cancellation(&self) -> CancellationToken {
        self.backend.cancellation()
    }

    /// The host kernel, when this context belongs to a host that supervises registrations.
    pub fn kernel(&self) -> Option<PluginKernel> {
        self.backend.kernel()
    }

    /// The kernel, or an error naming why this host cannot supervise the plugin.
    pub fn require_kernel(&self) -> Result<PluginKernel, PluginError> {
        self.kernel().ok_or_else(|| {
            PluginError::Kernel(format!(
                "the host for `{}` provides no reversible-effect kernel",
                self.owner
            ))
        })
    }

    /// Record one reversible registration.
    ///
    /// The host unwinds it on unmount even when the plugin's own `deactivate` does nothing, so
    /// a registration is never left to the plugin's good behaviour alone.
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

    pub fn register_service_key<T: Any + Send + Sync>(
        &self,
        key: &ServiceKey<T>,
        service: Arc<T>,
    ) -> Result<(), PluginError> {
        self.register_service(key.name(), service)
    }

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

    /// Contribute one optional API route surface to the host (`api.routes` seam).
    ///
    /// The plugin owns its router; the host keeps mount authority. The contribution is
    /// attributed to this plugin, validated against the seam's namespace rules, and mounted
    /// by the API host behind its shared transport policy. A host without an HTTP surface
    /// rejects the contribution; an optional surface treats that as a warn-and-continue.
    pub fn register_route<T: Any + Send + Sync>(
        &self,
        namespace: impl Into<String>,
        router: T,
    ) -> Result<(), PluginError> {
        self.describe_route(namespace, router, false)
    }

    /// Contribute one required API route surface: the surface is part of what this plugin
    /// is for, so a host that cannot mount it must fail this activation (with rollback)
    /// rather than report the plugin healthy without its surface. Propagate the error with
    /// `?` from `activate` to get that behavior.
    pub fn register_required_route<T: Any + Send + Sync>(
        &self,
        namespace: impl Into<String>,
        router: T,
    ) -> Result<(), PluginError> {
        self.describe_route(namespace, router, true)
    }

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

    pub fn service_key<T: Any + Send + Sync>(
        &self,
        key: &ServiceKey<T>,
    ) -> Result<Arc<T>, PluginError> {
        self.service(key.name())
    }

    /// Register an awaited disposer. External effects are not automatically reversed.
    pub fn on_shutdown<F>(&self, cleanup: F) -> Result<(), PluginError>
    where
        F: std::future::Future<Output = Result<(), String>> + Send + 'static,
    {
        self.backend.on_shutdown(Box::pin(cleanup))
    }

    /// Submit cooperative async work whose lifetime is owned by this plugin host.
    pub fn spawn_task<F>(&self, task: F) -> Result<(), PluginError>
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.require_permission("tasks.spawn")?;
        self.backend.spawn_task(Box::pin(task))
    }

    #[doc(hidden)]
    pub fn tool_names(&self) -> Vec<String> {
        self.backend.tool_names()
    }

    /// Compatibility helper for registration-only unit tests. Resource tests use a host.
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
            .unwrap_or_else(|error| error.into_inner());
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
        let mut tools = self.tools.lock().unwrap_or_else(|error| error.into_inner());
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
            .unwrap_or_else(|error| error.into_inner());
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
            .unwrap_or_else(|error| error.into_inner())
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
