#![forbid(unsafe_code)]
pub mod catalog;
pub mod composition;
pub mod factory;
pub mod host;
pub mod manifest;
mod scope;
mod scoped_context;

pub use composition::{
    CompiledComposition, CompositionInspection, PluginBundle, PluginComposition, PluginPatch,
    PluginProfile,
};
pub use factory::FactoryPlugin;
pub use scope::PluginHostLimits;
use scope::{bounded_callback, PluginScope};
use scoped_context::{ActivationGuard, ScopedContext};

pub use catalog::{
    default_catalog_path, load_catalog, Catalog, CatalogError, VerifiedCatalogPlugin, CATALOG_FILE,
};
pub use host::{
    default_plugin_directory, ExternalPluginHost, HostError, HostedPlugin, HostedTool,
    PluginTransport, StdioTransport, CALL_TIMEOUT, HOST_PROTOCOL_VERSION, MAX_HOSTED_TOOLS,
    MAX_HOSTED_TOOL_OUTPUT_BYTES, MAX_PLUGIN_STDERR_CHUNK_BYTES, MAX_PROTOCOL_FRAME_BYTES,
};
pub use manifest::{
    check_pin, discover, discover_report, hash_directory, load_manifest,
    validate_manifest as validate_external_manifest, CatalogEntry, ExternalPluginManifest,
    ExternalTool, ManifestError, PluginDiscoveryIssue, KNOWN_PERMISSIONS, MANIFEST_FILE,
    SUPPORTED_API_VERSION as EXTERNAL_API_VERSION,
};

use std::{
    any::{Any, TypeId},
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex, RwLock},
};

use async_trait::async_trait;
use futures_util::FutureExt;
use serde_json::Value;

pub use phoenix_plugin_sdk::{
    is_valid_plugin_id, is_valid_plugin_namespace, plan_activation, risk_level, validate_manifest,
    validate_service_name, validate_tool_spec, ApiRouteContribution, Cleanup, ContextBackend,
    Dispatch, EffectDescriptor, EffectId, EffectKind, EffectLimits, ErasedService, EventHandler,
    EventLimits, Forward, PhoenixPlugin, PhoenixTool, PhoenixToolContext, PhoenixToolRuntimeHandle,
    PluginActivation, PluginCategory, PluginContext, PluginError, PluginEvent, PluginFactory,
    PluginHealth, PluginKernel, PluginManifest, PluginState, PluginStatus, PluginTask, SeamBinding,
    SeamDefinition, SeamStatus, ServiceKey, UnwindReport, PLUGIN_API_VERSION,
    ROUTES_REGISTER_PERMISSION,
};

pub mod declarative;
pub mod plugin_registry_handle;
pub mod plugin_reload;
pub mod registry;
pub mod reload_order;

pub use declarative::DeclarativePlugin;
pub use plugin_registry_handle::{PluginRegistryHandle, RegistryEvent, RegistryStatus};
pub use plugin_reload::{
    fingerprint_plugin_tree, FnPluginLoader, PackagePluginLoader, PluginLayer, PluginLoader,
    PluginRegistration, PluginReloader, ReloadError, ReloadOutcome,
};
pub use registry::{
    DeclarativeTool, FilePluginStateStore, InstalledPackage, PackageManifest, PluginStateStore,
    Registry, RegistryError, RegistryState, ToolKind,
};
pub use reload_order::{dependency_order, OrderError};

pub struct SharedServicePlugin<T> {
    manifest: PluginManifest,
    service_name: String,
    service: Arc<T>,
}

impl<T> std::fmt::Debug for SharedServicePlugin<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SharedServicePlugin")
            .field("manifest", &self.manifest)
            .field("service_name", &self.service_name)
            .field(
                "service",
                &format_args!("Arc<{}>", std::any::type_name::<T>()),
            )
            .finish()
    }
}

impl<T> SharedServicePlugin<T>
where
    T: Any + Send + Sync + 'static,
{
    /// Build a shared-service plugin and its manifest.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when `service_name` is not a valid service name.
    pub fn new(
        id: impl Into<String>,
        version: impl Into<String>,
        category: impl Into<String>,
        subcategory: impl Into<String>,
        service_name: impl Into<String>,
        service: Arc<T>,
    ) -> Result<Self, PluginError> {
        let id = id.into();
        let service_name = service_name.into();
        validate_service_name(&service_name)?;
        let mut manifest = PluginManifest::new(id, version);
        manifest.category = Some(PluginCategory::new(category, subcategory));
        manifest
            .capabilities
            .push(format!("service.{service_name}"));
        manifest
            .requested_permissions
            .insert("services.register".into());
        Ok(Self {
            manifest,
            service_name,
            service,
        })
    }

    #[must_use]
    pub fn depends_on(mut self, plugin_id: impl Into<String>) -> Self {
        self.manifest.dependencies.push(plugin_id.into());
        self
    }

    #[must_use]
    pub fn provides(mut self, capability: impl Into<String>) -> Self {
        self.manifest.capabilities.push(capability.into());
        self
    }

    #[must_use]
    pub fn manifest_ref(&self) -> &PluginManifest {
        &self.manifest
    }
}

#[async_trait]
impl<T> PhoenixPlugin for SharedServicePlugin<T>
where
    T: Any + Send + Sync + 'static,
{
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        if settings.as_object().is_some_and(serde_json::Map::is_empty) {
            Ok(())
        } else {
            Err("shared-service adapters do not accept plugin-specific settings".into())
        }
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(self.service_name.clone(), self.service.clone())
            .map_err(|error| error.to_string())
    }
}

pub const DEFAULT_PLUGIN_HEALTH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Clone)]
pub struct PluginHealthChecker {
    plugins: Vec<(String, Arc<dyn PhoenixPlugin>)>,
    external_transports: Vec<(String, Arc<dyn PluginTransport>)>,
    seam_inventory: Vec<SeamStatus>,
    timeout: std::time::Duration,
}

impl std::fmt::Debug for PluginHealthChecker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginHealthChecker")
            .field("plugins", &self.plugins.len())
            .field("external_transports", &self.external_transports.len())
            .field("seam_inventory", &self.seam_inventory)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl Default for PluginHealthChecker {
    fn default() -> Self {
        Self {
            plugins: Vec::new(),
            external_transports: Vec::new(),
            seam_inventory: Vec::new(),
            timeout: DEFAULT_PLUGIN_HEALTH_TIMEOUT,
        }
    }
}

impl PluginHealthChecker {
    /// Set the health-check timeout.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError::InvalidHealthTimeout`] when `timeout` is zero.
    pub fn with_timeout(mut self, timeout: std::time::Duration) -> Result<Self, PluginError> {
        if timeout.is_zero() {
            return Err(PluginError::InvalidHealthTimeout);
        }
        self.timeout = timeout;
        Ok(self)
    }

    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        self.plugins.extend(other.plugins);
        self.external_transports.extend(other.external_transports);
        self.seam_inventory.extend(other.seam_inventory);
        self.timeout = self.timeout.min(other.timeout);
        self
    }

    #[must_use]
    pub fn with_seam_inventory(mut self, inventory: Vec<SeamStatus>) -> Self {
        self.seam_inventory = inventory;
        self
    }

    #[must_use]
    pub fn seam_inventory(&self) -> &[SeamStatus] {
        &self.seam_inventory
    }

    pub(crate) fn with_external_transports(
        mut self,
        transports: Vec<(String, Arc<dyn PluginTransport>)>,
    ) -> Self {
        self.external_transports = transports;
        self
    }

    pub async fn check(&self) -> Vec<PluginHealth> {
        let checks = self.plugins.iter().map(|(plugin_id, plugin)| {
            let id = plugin_id.clone();
            let plugin = plugin.clone();
            let timeout = self.timeout;
            async move {
                let check = std::panic::AssertUnwindSafe(tokio::time::timeout(
                    timeout,
                    plugin.health_check(),
                ))
                .catch_unwind()
                .await;
                match check {
                    Ok(Ok(Ok(()))) => PluginHealth {
                        id,
                        healthy: true,
                        message: None,
                    },
                    Ok(Ok(Err(message))) => PluginHealth {
                        id,
                        healthy: false,
                        message: Some(message),
                    },
                    Ok(Err(_)) => PluginHealth {
                        id,
                        healthy: false,
                        message: Some(format!("health check exceeded {} ms", timeout.as_millis())),
                    },
                    Err(_) => PluginHealth {
                        id,
                        healthy: false,
                        message: Some("health check panicked".into()),
                    },
                }
            }
        });
        let mut health = futures_util::future::join_all(checks).await;
        let external_checks = self
            .external_transports
            .iter()
            .map(|(plugin_id, transport)| {
                let id = plugin_id.clone();
                let transport = transport.clone();
                async move {
                    let check = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        transport.health_check(&id)
                    }));
                    match check {
                        Ok(Ok(())) => PluginHealth {
                            id,
                            healthy: true,
                            message: None,
                        },
                        Ok(Err(error)) => PluginHealth {
                            id,
                            healthy: false,
                            message: Some(error.to_string()),
                        },
                        Err(_) => PluginHealth {
                            id,
                            healthy: false,
                            message: Some("health check panicked".into()),
                        },
                    }
                }
            });
        health.extend(futures_util::future::join_all(external_checks).await);
        health
    }
}

type ServiceStoreKey = (String, TypeId);
type ToolStore = HashMap<String, (String, Arc<dyn PhoenixTool>)>;
pub(crate) type RouteStore = Vec<ApiRouteContribution>;

/// Owner recorded for services the host itself registers.
///
/// The angle brackets cannot appear in a plugin id (ids admit only lowercase
/// ASCII letters, digits, `-`, `_` and dots), so this marker can never collide
/// with a plugin owner and plugin teardown never removes a host service.
const HOST_SERVICE_OWNER: &str = "<host>";

#[derive(Default)]
struct ServiceStore {
    values: HashMap<ServiceStoreKey, (String, ErasedService)>,
}

pub struct PluginHost {
    services: Arc<RwLock<ServiceStore>>,
    /// Services registered by the host itself, removed when the host drops.
    ///
    /// They live in the same [`ServiceStore`] as plugin services so plugins
    /// resolve them through the normal context path, but they are tracked
    /// here so plugin teardown never removes them and host teardown does.
    host_services: Mutex<BTreeSet<ServiceStoreKey>>,
    tools: Arc<RwLock<ToolStore>>,
    routes: Arc<RwLock<RouteStore>>,
    active: Vec<ActivePlugin>,
    pending: Option<ActivePlugin>,
    statuses: Vec<PluginStatus>,
    limits: PluginHostLimits,
    kernel: PluginKernel,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginHost")
            .field(
                "services",
                &self
                    .services
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .values
                    .len(),
            )
            .field(
                "host_services",
                &self
                    .host_services
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .len(),
            )
            .field(
                "tools",
                &self
                    .tools
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .len(),
            )
            .field(
                "routes",
                &self
                    .routes
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .len(),
            )
            .field("active", &self.active.len())
            .field("pending", &self.pending.is_some())
            .field("statuses", &self.statuses.len())
            .field("limits", &self.limits)
            .field("kernel", &self.kernel)
            .finish()
    }
}

#[derive(Default)]
pub struct PluginSet {
    plugins: Vec<Arc<dyn PhoenixPlugin>>,
    ids: BTreeSet<String>,
    activation: BTreeMap<String, PluginActivation>,
    required: BTreeSet<String>,
}

impl std::fmt::Debug for PluginSet {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginSet")
            .field("plugins", &self.plugins.len())
            .field("ids", &self.ids)
            .field("activation", &self.activation)
            .field("required", &self.required)
            .finish()
    }
}

impl PluginSet {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a plugin to the set.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when the plugin manifest is invalid or a plugin
    /// with the same id is already registered.
    pub fn register(&mut self, plugin: Arc<dyn PhoenixPlugin>) -> Result<(), PluginError> {
        let manifest = plugin.manifest();
        validate_manifest(&manifest)?;
        if !self.ids.insert(manifest.id.clone()) {
            return Err(PluginError::DuplicatePlugin(manifest.id));
        }
        self.plugins.push(plugin);
        Ok(())
    }

    /// Register the plugin produced by `factory`.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when the factory manifest is invalid or its
    /// plugin id is already registered.
    pub fn register_factory(&mut self, factory: Arc<dyn PluginFactory>) -> Result<(), PluginError> {
        self.register(Arc::new(FactoryPlugin::new(factory)?))
    }

    /// Require `plugin_id` to be enabled in the mounted composition.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError::UnknownPluginConfiguration`] when the set holds
    /// no plugin with that id.
    pub fn require(&mut self, plugin_id: &str) -> Result<(), PluginError> {
        if !self.ids.contains(plugin_id) {
            return Err(PluginError::UnknownPluginConfiguration(plugin_id.into()));
        }
        self.required.insert(plugin_id.into());
        Ok(())
    }

    fn check_required(
        &self,
        configuration: &BTreeMap<String, PluginActivation>,
    ) -> Result<(), PluginError> {
        for id in &self.required {
            if configuration
                .get(id)
                .is_some_and(|activation| !activation.enabled)
            {
                return Err(PluginError::MissingDependency {
                    plugin: "host.composition".into(),
                    dependency: id.clone(),
                });
            }
        }
        Ok(())
    }

    /// Compile a composition against this set's manifests and activation.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when the composition cannot be compiled or a
    /// required plugin is disabled.
    pub fn compile_composition(
        &self,
        defaults: &BTreeMap<String, PluginActivation>,
        operator: &BTreeMap<String, PluginActivation>,
        composition: &PluginComposition,
    ) -> Result<CompiledComposition, PluginError> {
        let mut operator = operator.clone();
        operator.extend(self.activation.clone());
        let compiled =
            composition::compile_composition(&self.manifests(), defaults, &operator, composition)?;
        self.check_required(&compiled.activation)?;
        Ok(compiled)
    }

    /// Compile `composition` and mount the set on `host`.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when the composition cannot be compiled or the
    /// host refuses the mount.
    pub async fn mount_composition(
        self,
        host: &mut PluginHost,
        defaults: &BTreeMap<String, PluginActivation>,
        operator: &BTreeMap<String, PluginActivation>,
        composition: &PluginComposition,
    ) -> Result<(), PluginError> {
        let compiled = self.compile_composition(defaults, operator, composition)?;
        host.mount(self.plugins, &compiled.activation).await
    }

    #[must_use]
    pub fn contains(&self, plugin_id: &str) -> bool {
        self.ids.contains(plugin_id)
    }

    /// Set the activation for `plugin_id`.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError::UnknownPluginConfiguration`] when the set holds
    /// no plugin with that id.
    pub fn configure(
        &mut self,
        plugin_id: &str,
        activation: PluginActivation,
    ) -> Result<(), PluginError> {
        if !self.ids.contains(plugin_id) {
            return Err(PluginError::UnknownPluginConfiguration(
                plugin_id.to_owned(),
            ));
        }
        self.activation.insert(plugin_id.to_owned(), activation);
        Ok(())
    }

    #[must_use]
    pub fn manifests(&self) -> Vec<PluginManifest> {
        self.plugins
            .iter()
            .map(|plugin| plugin.manifest())
            .collect()
    }

    /// Mount the set on `host` with its own activation.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when a required plugin is disabled or the host
    /// refuses the mount.
    pub async fn mount(self, host: &mut PluginHost) -> Result<(), PluginError> {
        self.check_required(&self.activation)?;
        host.mount(self.plugins, &self.activation).await
    }

    /// Mount the set on `host`, layering `configuration` over its activation.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when a required plugin is disabled or the host
    /// refuses the mount.
    pub async fn mount_with_config(
        self,
        host: &mut PluginHost,
        configuration: &BTreeMap<String, PluginActivation>,
    ) -> Result<(), PluginError> {
        let mut activation = configuration.clone();
        activation.extend(self.activation);
        for id in &self.required {
            if activation
                .get(id)
                .is_some_and(|configuration| !configuration.enabled)
            {
                return Err(PluginError::MissingDependency {
                    plugin: "host.composition".into(),
                    dependency: id.clone(),
                });
            }
        }
        host.mount(self.plugins, &activation).await
    }
}

struct ActivePlugin {
    plugin: Arc<dyn PhoenixPlugin>,
    manifest: PluginManifest,
    scope: Arc<PluginScope>,
    backend: Arc<ScopedContext>,
}

impl Drop for ActivePlugin {
    fn drop(&mut self) {
        self.scope.discard();
        scoped_context::remove_registrations(
            &self.manifest.id,
            &self.backend.services,
            &self.backend.tools,
            &self.backend.routes,
        );
    }
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::new()
    }
}

/// One declared plugin and the manifest it announced.
type DeclaredPlugin = (Arc<dyn PhoenixPlugin>, PluginManifest);
/// Declared plugins keyed by plugin id.
type DeclaredPlugins = BTreeMap<String, DeclaredPlugin>;

fn declare_plugins(plugins: Vec<Arc<dyn PhoenixPlugin>>) -> Result<DeclaredPlugins, PluginError> {
    let mut declared = BTreeMap::new();
    for plugin in plugins {
        let manifest = plugin.manifest();
        validate_manifest(&manifest)?;
        if declared
            .insert(manifest.id.clone(), (plugin, manifest.clone()))
            .is_some()
        {
            return Err(PluginError::DuplicatePlugin(manifest.id));
        }
    }
    Ok(declared)
}

/// Reject a mount configuration whose dependencies or grants are incomplete.
fn validate_enabled(
    declared: &DeclaredPlugins,
    enabled: &BTreeSet<String>,
    config: &BTreeMap<String, PluginActivation>,
) -> Result<(), PluginError> {
    for id in enabled {
        let Some((_, manifest)) = declared.get(id) else {
            return Err(PluginError::UnknownPluginConfiguration(id.clone()));
        };
        for dependency in &manifest.dependencies {
            if !enabled.contains(dependency) {
                return Err(PluginError::MissingDependency {
                    plugin: id.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
        let grants = config.get(id).map(|cfg| &cfg.grants);
        for permission in &manifest.requested_permissions {
            if !grants.is_some_and(|set| set.contains(permission)) {
                return Err(PluginError::PermissionDenied {
                    plugin: id.clone(),
                    permission: permission.clone(),
                });
            }
        }
    }
    Ok(())
}

impl PluginHost {
    #[must_use]
    pub fn new() -> Self {
        Self {
            services: Arc::new(RwLock::new(ServiceStore::default())),
            host_services: Mutex::new(BTreeSet::new()),
            tools: Arc::new(RwLock::new(HashMap::new())),
            routes: Arc::new(RwLock::new(Vec::new())),
            active: Vec::new(),
            pending: None,
            statuses: Vec::new(),
            limits: PluginHostLimits::default(),
            kernel: PluginKernel::new(),
        }
    }

    /// Build a host with explicit resource limits.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when the limits are invalid.
    pub fn with_limits(limits: PluginHostLimits) -> Result<Self, PluginError> {
        limits.validate()?;
        let mut host = Self::new();
        host.limits = limits;
        Ok(host)
    }

    /// Mount `plugins` on this host with `config`.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when the host is already mounted, a manifest is
    /// invalid, a plugin is declared twice, the configuration names an unknown
    /// plugin, a dependency is missing, a permission is not granted, the
    /// activation order cannot be planned, settings are invalid, or a plugin
    /// activation fails.
    pub async fn mount(
        &mut self,
        plugins: Vec<Arc<dyn PhoenixPlugin>>,
        config: &BTreeMap<String, PluginActivation>,
    ) -> Result<(), PluginError> {
        if !self.active.is_empty() || self.pending.is_some() {
            return Err(PluginError::InvalidManifest(
                "plugin host is already mounted".into(),
            ));
        }
        let declared = declare_plugins(plugins)?;
        if let Some(unknown) = config.keys().find(|id| !declared.contains_key(*id)) {
            return Err(PluginError::UnknownPluginConfiguration(unknown.clone()));
        }
        let enabled = declared
            .keys()
            .filter(|id| config.get(*id).is_none_or(|cfg| cfg.enabled))
            .cloned()
            .collect::<BTreeSet<_>>();
        validate_enabled(&declared, &enabled, config)?;
        let manifests = declared
            .values()
            .map(|(_, manifest)| manifest.clone())
            .collect::<Vec<_>>();
        let order = plan_activation(&manifests, config)?;
        self.statuses = declared
            .iter()
            .map(|(id, (_, manifest))| PluginStatus {
                id: id.clone(),
                version: manifest.version.clone(),
                category: manifest.category.clone(),
                dependencies: manifest.dependencies.clone(),
                capabilities: manifest.capabilities.clone(),
                requested_permissions: manifest.requested_permissions.iter().cloned().collect(),
                granted_permissions: config
                    .get(id)
                    .map(|cfg| cfg.grants.iter().cloned().collect())
                    .unwrap_or_default(),
                state: if enabled.contains(id) {
                    PluginState::Stopped
                } else {
                    PluginState::Disabled
                },
                failure_reason: None,
            })
            .collect();

        for id in &order {
            let Some((plugin, _)) = declared.get(id) else {
                return Err(PluginError::UnknownPluginConfiguration(id.clone()));
            };
            let activation = config.get(id).cloned().unwrap_or_default();
            if let Err(message) = plugin.validate_settings(&activation.settings) {
                if let Some(status) = self
                    .statuses
                    .iter_mut()
                    .find(|status| status.id == id.as_str())
                {
                    status.state = PluginState::Failed;
                    status.failure_reason = Some(message.clone());
                }
                return Err(PluginError::Activation {
                    plugin: id.clone(),
                    message: format!("invalid plugin settings: {message}"),
                });
            }
        }

        for id in order {
            let (plugin, manifest) = declared
                .get(&id)
                .cloned()
                .ok_or_else(|| PluginError::UnknownPluginConfiguration(id.clone()))?;
            let mut activation = config.get(&id).cloned().unwrap_or_default();
            activation
                .grants
                .retain(|permission| manifest.requested_permissions.contains(permission));
            let scope = Arc::new(PluginScope::new(id.clone(), self.limits.clone()));
            let backend = Arc::new(ScopedContext {
                owner: id.clone(),
                scope: scope.clone(),
                services: self.services.clone(),
                tools: self.tools.clone(),
                routes: self.routes.clone(),
                kernel: self.kernel.clone(),
            });
            let context = PluginContext::from_backend(id.clone(), activation, backend.clone());
            self.pending = Some(ActivePlugin {
                plugin: plugin.clone(),
                manifest: manifest.clone(),
                scope,
                backend: backend.clone(),
            });
            let mut guard = ActivationGuard {
                context: backend,
                armed: true,
            };
            let result = std::panic::AssertUnwindSafe(plugin.activate(context))
                .catch_unwind()
                .await
                .unwrap_or_else(|_| Err("plugin activation panicked".into()));
            guard.armed = false;
            if let Err(message) = result {
                let mut reported_message = message.clone();
                if let Some(pending) = self.pending.take() {
                    if let Some(cleanup_error) = self.stop_plugin(&pending).await {
                        tracing::error!(
                            plugin = %id,
                            activation_error = %message,
                            cleanup_error = %cleanup_error,
                            "plugin cleanup failed after activation error"
                        );
                        reported_message = format!(
                        "{message}; cleanup after failed activation also failed: {cleanup_error}"
                    );
                    }
                }
                if let Some(status) = self.statuses.iter_mut().find(|status| status.id == id) {
                    status.state = PluginState::Failed;
                    status.failure_reason = Some(reported_message.clone());
                }
                self.rollback().await;
                return Err(PluginError::Activation {
                    plugin: id,
                    message: reported_message,
                });
            }
            if let Some(status) = self.statuses.iter_mut().find(|status| status.id == id) {
                status.state = PluginState::Active;
            }
            if let Some(active) = self.pending.take() {
                self.active.push(active);
            }
        }
        Ok(())
    }

    /// Activate one more plugin on an already mounted host.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError`] when the host is not mounted or an activation is
    /// in progress, the manifest is invalid, the plugin is already registered,
    /// a dependency is missing, a permission is not granted, settings are
    /// invalid, or the activation fails.
    pub async fn mount_additional(
        &mut self,
        plugin: Arc<dyn PhoenixPlugin>,
        mut activation: PluginActivation,
    ) -> Result<(), PluginError> {
        if self.active.is_empty() || self.pending.is_some() {
            return Err(PluginError::InvalidManifest(
                "additional plugins require a mounted host with no activation in progress".into(),
            ));
        }

        let manifest = plugin.manifest();
        validate_manifest(&manifest)?;
        if self.statuses.iter().any(|status| status.id == manifest.id) {
            return Err(PluginError::DuplicatePlugin(manifest.id));
        }

        if activation.enabled {
            for dependency in &manifest.dependencies {
                if !self
                    .active
                    .iter()
                    .any(|active| active.manifest.id == *dependency)
                {
                    return Err(PluginError::MissingDependency {
                        plugin: manifest.id.clone(),
                        dependency: dependency.clone(),
                    });
                }
            }
            for permission in &manifest.requested_permissions {
                if !activation.grants.contains(permission) {
                    return Err(PluginError::PermissionDenied {
                        plugin: manifest.id.clone(),
                        permission: permission.clone(),
                    });
                }
            }
        }

        let requested_permissions = manifest.requested_permissions.iter().cloned().collect();
        activation
            .grants
            .retain(|permission| manifest.requested_permissions.contains(permission));
        let status = PluginStatus {
            id: manifest.id.clone(),
            version: manifest.version.clone(),
            category: manifest.category.clone(),
            dependencies: manifest.dependencies.clone(),
            capabilities: manifest.capabilities.clone(),
            requested_permissions,
            granted_permissions: activation.grants.iter().cloned().collect(),
            state: if activation.enabled {
                PluginState::Stopped
            } else {
                PluginState::Disabled
            },
            failure_reason: None,
        };
        self.statuses.push(status);
        if !activation.enabled {
            return Ok(());
        }

        if let Err(message) = plugin.validate_settings(&activation.settings) {
            if let Some(status) = self.statuses.last_mut() {
                status.state = PluginState::Failed;
                status.failure_reason = Some(message.clone());
            }
            return Err(PluginError::Activation {
                plugin: manifest.id,
                message: format!("invalid plugin settings: {message}"),
            });
        }

        let scope = Arc::new(PluginScope::new(manifest.id.clone(), self.limits.clone()));
        let backend = Arc::new(ScopedContext {
            owner: manifest.id.clone(),
            scope: scope.clone(),
            services: self.services.clone(),
            tools: self.tools.clone(),
            routes: self.routes.clone(),
            kernel: self.kernel.clone(),
        });
        let context = PluginContext::from_backend(manifest.id.clone(), activation, backend.clone());
        self.pending = Some(ActivePlugin {
            plugin: plugin.clone(),
            manifest: manifest.clone(),
            scope,
            backend: backend.clone(),
        });
        let mut guard = ActivationGuard {
            context: backend,
            armed: true,
        };
        let result = std::panic::AssertUnwindSafe(plugin.activate(context))
            .catch_unwind()
            .await
            .unwrap_or_else(|_| Err("plugin activation panicked".into()));
        guard.armed = false;
        if let Err(message) = result {
            let mut reported_message = message.clone();
            if let Some(pending) = self.pending.take() {
                if let Some(cleanup_error) = self.stop_plugin(&pending).await {
                    tracing::error!(
                        plugin = %manifest.id,
                        activation_error = %message,
                        cleanup_error = %cleanup_error,
                        "plugin cleanup failed after additional activation error"
                    );
                    reported_message = format!(
                        "{message}; cleanup after failed activation also failed: {cleanup_error}"
                    );
                }
            }
            if let Some(status) = self.statuses.last_mut() {
                status.state = PluginState::Failed;
                status.failure_reason = Some(reported_message.clone());
            }
            return Err(PluginError::Activation {
                plugin: manifest.id,
                message: reported_message,
            });
        }

        if let Some(status) = self.statuses.last_mut() {
            status.state = PluginState::Active;
        }
        if let Some(active) = self.pending.take() {
            self.active.push(active);
        }
        Ok(())
    }

    pub fn statuses(&self) -> &[PluginStatus] {
        &self.statuses
    }

    pub fn kernel(&self) -> &PluginKernel {
        &self.kernel
    }

    /// Resolve a registered service by name and type.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError::MissingService`] when no service has that name,
    /// or [`PluginError::ServiceTypeMismatch`] when it exists with another
    /// type.
    pub fn service<T: Any + Send + Sync>(&self, name: &str) -> Result<Arc<T>, PluginError> {
        let store = self
            .services
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some((_, service)) = store.values.get(&(name.to_owned(), TypeId::of::<T>())) else {
            let exists = store
                .values
                .keys()
                .any(|(registered, _)| registered == name);
            return Err(if exists {
                PluginError::ServiceTypeMismatch {
                    service: name.to_owned(),
                }
            } else {
                PluginError::MissingService {
                    service: name.to_owned(),
                }
            });
        };
        Arc::downcast::<T>(service.clone()).map_err(|_| PluginError::ServiceTypeMismatch {
            service: name.to_owned(),
        })
    }

    /// Register a host-owned service for plugins to resolve.
    ///
    /// This is the composition-side counterpart of
    /// [`PluginContext::register_service`]: the host owns the instance (for
    /// example a storage repository built from the runtime it already holds)
    /// instead of a plugin activation. Host-owned services are tracked
    /// separately from plugin registrations and are removed when the
    /// [`PluginHost`] drops, not when a plugin deactivates.
    ///
    /// Registration grants nothing by itself. A plugin still resolves the
    /// service through [`PluginContext::service`], which checks the plugin
    /// activation's `accessible_services`; a plugin without that grant gets
    /// [`PluginError::ServiceAccessDenied`] exactly as for a plugin-owned
    /// service.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError::InvalidManifest`] when `name` is not a valid
    /// service name, and [`PluginError::DuplicateService`] when a service of
    /// the same name and type is already registered (by the host or a
    /// plugin).
    pub fn register_service<T: Any + Send + Sync>(
        &self,
        name: impl Into<String>,
        service: Arc<T>,
    ) -> Result<(), PluginError> {
        let name = name.into();
        validate_service_name(&name)?;
        let key = (name, TypeId::of::<T>());
        let mut host_services = self
            .host_services
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut store = self
            .services
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((owner, _)) = store.values.get(&key) {
            return Err(PluginError::DuplicateService {
                service: key.0.clone(),
                owner: owner.clone(),
            });
        }
        let service: ErasedService = service;
        store
            .values
            .insert(key.clone(), (HOST_SERVICE_OWNER.to_owned(), service));
        host_services.insert(key);
        Ok(())
    }

    /// Typed convenience over [`PluginHost::register_service`].
    ///
    /// # Errors
    ///
    /// Same as [`PluginHost::register_service`].
    pub fn register_service_key<T: Any + Send + Sync>(
        &self,
        key: &ServiceKey<T>,
        service: Arc<T>,
    ) -> Result<(), PluginError> {
        self.register_service(key.name(), service)
    }

    pub async fn health(&self) -> Vec<PluginHealth> {
        self.health_checker().check().await
    }

    pub fn health_checker(&self) -> PluginHealthChecker {
        PluginHealthChecker {
            plugins: self
                .active
                .iter()
                .map(|active| (active.manifest.id.clone(), active.plugin.clone()))
                .collect(),
            external_transports: Vec::new(),
            seam_inventory: Vec::new(),
            timeout: DEFAULT_PLUGIN_HEALTH_TIMEOUT,
        }
    }

    pub fn tools(&self) -> Vec<Arc<dyn PhoenixTool>> {
        self.tools
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .map(|(_, tool)| tool.clone())
            .collect()
    }

    pub fn route_contributions(&self) -> Vec<ApiRouteContribution> {
        self.routes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Deactivate every mounted plugin and collect the first failure.
    ///
    /// # Errors
    ///
    /// Returns [`PluginError::Shutdown`] for the first plugin whose
    /// deactivation failed; the remaining plugins are still shut down.
    pub async fn shutdown(&mut self) -> Result<(), PluginError> {
        let mut first_error = None;
        if let Some(pending) = self.pending.take() {
            let shutdown_failure = self.stop_plugin(&pending).await;
            if let Some(message) = &shutdown_failure {
                first_error = Some(PluginError::Shutdown {
                    plugin: pending.manifest.id.clone(),
                    message: message.clone(),
                });
            }
            if let Some(status) = self
                .statuses
                .iter_mut()
                .find(|status| status.id == pending.manifest.id)
            {
                status.state = PluginState::Stopped;
                if let Some(message) = shutdown_failure {
                    status.failure_reason = Some(format!("shutdown failed: {message}"));
                }
            }
        }
        while let Some(active) = self.active.pop() {
            let shutdown_failure = self.stop_plugin(&active).await;
            if let Some(message) = &shutdown_failure {
                let error = PluginError::Shutdown {
                    plugin: active.manifest.id.clone(),
                    message: message.clone(),
                };
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
            if let Some(status) = self
                .statuses
                .iter_mut()
                .find(|s| s.id == active.manifest.id)
            {
                status.state = PluginState::Stopped;
                if let Some(message) = shutdown_failure {
                    status.failure_reason = Some(format!("shutdown failed: {message}"));
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    async fn stop_plugin(&self, active: &ActivePlugin) -> Option<String> {
        let deadline = tokio::time::Instant::now() + self.limits.shutdown_timeout;
        active.scope.begin_shutdown();
        let mut errors = Vec::new();
        if let Err(message) = bounded_callback(deadline, active.plugin.deactivate()).await {
            errors.push(message);
        }
        errors.extend(active.scope.shutdown(deadline).await);
        let remaining = deadline
            .saturating_duration_since(tokio::time::Instant::now())
            .max(std::time::Duration::from_millis(1));
        let release = self
            .kernel
            .release_plugin(&active.manifest.id, remaining)
            .await;
        if !release.is_clean() {
            errors.push(release.summary());
            for failure in &release.effects.failures {
                errors.push(format!(
                    "effect `{}` ({}) could not be released: {}",
                    failure.effect.label,
                    failure.effect.kind.as_str(),
                    failure.message
                ));
            }
        }
        self.remove_services(&active.manifest.id);
        if errors.is_empty() {
            None
        } else {
            Some(errors.join("; "))
        }
    }

    fn remove_services(&self, owner: &str) {
        scoped_context::remove_registrations(owner, &self.services, &self.tools, &self.routes);
    }

    async fn rollback(&mut self) {
        while let Some(active) = self.active.pop() {
            let shutdown_failure = self.stop_plugin(&active).await;
            if let Some(message) = &shutdown_failure {
                tracing::error!(
                    plugin = %active.manifest.id,
                    error = %message,
                    "plugin cleanup failed during activation rollback"
                );
            }
            if let Some(status) = self
                .statuses
                .iter_mut()
                .find(|s| s.id == active.manifest.id)
            {
                status.state = PluginState::Stopped;
                if let Some(message) = shutdown_failure {
                    status.failure_reason = Some(format!(
                        "cleanup failed during activation rollback: {message}"
                    ));
                }
            }
        }
    }
}

impl Drop for PluginHost {
    fn drop(&mut self) {
        for active in self.active.iter().chain(self.pending.iter()) {
            active.scope.discard();
            self.kernel.effects.forget_plugin(&active.manifest.id);
            self.remove_services(&active.manifest.id);
        }
        // Host-owned services outlive plugin teardown and disappear with the
        // host that registered them.
        let host_services = self
            .host_services
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut store = self
            .services
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for key in std::mem::take(host_services) {
            store.values.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
    use serde_json::json;
    use std::sync::Mutex;

    struct TestPlugin {
        manifest: PluginManifest,
        order: Arc<Mutex<Vec<String>>>,
        fail: bool,
    }

    #[async_trait]
    impl PhoenixPlugin for TestPlugin {
        fn manifest(&self) -> PluginManifest {
            self.manifest.clone()
        }
        async fn activate(&self, context: PluginContext) -> Result<(), String> {
            self.order
                .lock()
                .unwrap()
                .push(format!("+{}", self.manifest.id));
            if self.fail {
                return Err("requested test failure".into());
            }
            if self.manifest.id == "app" {
                let dependency = context
                    .service::<String>("test.value.core")
                    .map_err(|error| error.to_string())?;
                if dependency.as_str() != "core" {
                    return Err("dependency service did not match".into());
                }
            }
            context
                .register_service(
                    format!("test.value.{}", self.manifest.id),
                    Arc::new(self.manifest.id.clone()),
                )
                .map_err(|e| e.to_string())?;
            Ok(())
        }
        async fn deactivate(&self) -> Result<(), String> {
            self.order
                .lock()
                .unwrap()
                .push(format!("-{}", self.manifest.id));
            Ok(())
        }
    }

    fn plugin(
        id: &str,
        deps: &[&str],
        order: Arc<Mutex<Vec<String>>>,
        fail: bool,
    ) -> Arc<dyn PhoenixPlugin> {
        let mut manifest = PluginManifest::new(id, "1.0.0");
        manifest.dependencies = deps.iter().map(|dep| (*dep).into()).collect();
        manifest
            .requested_permissions
            .insert("services.register".into());
        Arc::new(TestPlugin {
            manifest,
            order,
            fail,
        })
    }

    #[test]
    fn plugin_category_is_optional_and_round_trips() {
        let legacy: PluginManifest = serde_json::from_value(json!({
            "id": "legacy.plugin",
            "version": "1.0.0",
            "api_version": PLUGIN_API_VERSION
        }))
        .unwrap();
        assert_eq!(legacy.category, None);

        let mut categorized = PluginManifest::new("phoenix.models.openai", "1.0.0");
        categorized.category = Some(PluginCategory::new("models", "provider"));
        let decoded: PluginManifest =
            serde_json::from_value(serde_json::to_value(&categorized).unwrap()).unwrap();
        assert_eq!(decoded, categorized);
    }

    #[tokio::test]
    async fn invalid_plugin_category_is_rejected_before_activation() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut categorized = PluginManifest::new("categorized.plugin", "1.0.0");
        categorized.category = Some(PluginCategory::new("Models", "provider"));
        let plugin: Arc<dyn PhoenixPlugin> = Arc::new(TestPlugin {
            manifest: categorized,
            order: order.clone(),
            fail: false,
        });
        let mut host = PluginHost::new();
        let result = host.mount(vec![plugin], &BTreeMap::new()).await;
        assert!(matches!(result, Err(PluginError::InvalidManifest(_))));
        assert!(order.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn malformed_dependency_ids_are_rejected_before_activation() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut invalid = PluginManifest::new("valid.plugin", "1.0.0");
        invalid.dependencies.push("Invalid.Dependency".into());
        let plugin: Arc<dyn PhoenixPlugin> = Arc::new(TestPlugin {
            manifest: invalid,
            order: order.clone(),
            fail: false,
        });
        let mut host = PluginHost::new();

        let result = host.mount(vec![plugin], &BTreeMap::new()).await;

        assert!(matches!(result, Err(PluginError::InvalidManifest(_))));
        assert!(order.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn plugin_set_validates_composition_and_uses_host_lifecycle() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut set = PluginSet::new();
        set.register(plugin("set.core", &[], order.clone(), false))
            .unwrap();
        assert!(matches!(
            set.register(plugin("set.core", &[], order.clone(), false)),
            Err(PluginError::DuplicatePlugin(id)) if id == "set.core"
        ));
        assert!(matches!(
            set.configure("missing", PluginActivation::default()),
            Err(PluginError::UnknownPluginConfiguration(id)) if id == "missing"
        ));

        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        set.configure("set.core", activation).unwrap();
        assert_eq!(set.manifests()[0].id, "set.core");

        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert_eq!(host.statuses()[0].state, PluginState::Active);
        host.shutdown().await.unwrap();
        assert_eq!(
            *order.lock().unwrap(),
            vec!["+set.core".to_string(), "-set.core".to_string()]
        );
    }

    struct SettingsValidationPlugin;

    #[async_trait]
    impl PhoenixPlugin for SettingsValidationPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new("phoenix.test.settings", "1.0.0")
        }

        fn validate_settings(&self, settings: &Value) -> Result<(), String> {
            if settings
                .get("required_endpoint")
                .and_then(Value::as_str)
                .is_some()
            {
                Ok(())
            } else {
                Err("required_endpoint must be configured".into())
            }
        }

        async fn activate(&self, _context: PluginContext) -> Result<(), String> {
            Err("activation must not run after invalid settings".into())
        }
    }

    #[tokio::test]
    async fn invalid_plugin_settings_fail_before_activation_and_are_reported() {
        let mut host = PluginHost::new();
        let result = host
            .mount(vec![Arc::new(SettingsValidationPlugin)], &BTreeMap::new())
            .await;
        assert!(matches!(result, Err(PluginError::Activation { .. })));
        let status = &host.statuses()[0];
        assert_eq!(status.state, PluginState::Failed);
        assert_eq!(
            status.failure_reason.as_deref(),
            Some("required_endpoint must be configured")
        );
    }

    struct LifecycleFailurePlugin {
        id: &'static str,
        activation_error: Option<&'static str>,
        deactivation_error: Option<&'static str>,
    }

    #[async_trait]
    impl PhoenixPlugin for LifecycleFailurePlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new(self.id, "1.0.0")
        }

        async fn activate(&self, _context: PluginContext) -> Result<(), String> {
            self.activation_error
                .map_or(Ok(()), |message| Err(message.into()))
        }

        async fn deactivate(&self) -> Result<(), String> {
            self.deactivation_error
                .map_or(Ok(()), |message| Err(message.into()))
        }
    }

    #[tokio::test]
    async fn shutdown_failure_is_retained_in_plugin_status() {
        let mut host = PluginHost::new();
        host.mount(
            vec![Arc::new(LifecycleFailurePlugin {
                id: "phoenix.test.shutdown_failure",
                activation_error: None,
                deactivation_error: Some("resource close failed"),
            })],
            &BTreeMap::new(),
        )
        .await
        .unwrap();

        assert!(matches!(
            host.shutdown().await,
            Err(PluginError::Shutdown { .. })
        ));
        let status = &host.statuses()[0];
        assert_eq!(status.state, PluginState::Stopped);
        assert_eq!(
            status.failure_reason.as_deref(),
            Some("shutdown failed: resource close failed")
        );
    }

    #[tokio::test]
    async fn activation_cleanup_failure_is_reported_with_original_failure() {
        let mut host = PluginHost::new();
        let result = host
            .mount(
                vec![Arc::new(LifecycleFailurePlugin {
                    id: "phoenix.test.activation_cleanup_failure",
                    activation_error: Some("initialization failed"),
                    deactivation_error: Some("partial resource cleanup failed"),
                })],
                &BTreeMap::new(),
            )
            .await;

        assert!(matches!(
            result,
            Err(PluginError::Activation { message, .. })
                if message.contains("initialization failed")
                    && message.contains("partial resource cleanup failed")
        ));
        assert!(host.statuses()[0]
            .failure_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("partial resource cleanup failed")));
    }

    #[tokio::test]
    async fn rollback_cleanup_failure_is_preserved_in_stopped_plugin_status() {
        let mut host = PluginHost::new();
        let result = host
            .mount(
                vec![
                    Arc::new(LifecycleFailurePlugin {
                        id: "phoenix.test.a_rollback_cleanup",
                        activation_error: None,
                        deactivation_error: Some("rollback close failed"),
                    }),
                    Arc::new(LifecycleFailurePlugin {
                        id: "phoenix.test.z_activation_failure",
                        activation_error: Some("later activation failed"),
                        deactivation_error: None,
                    }),
                ],
                &BTreeMap::new(),
            )
            .await;

        assert!(matches!(result, Err(PluginError::Activation { .. })));
        let status = host
            .statuses()
            .iter()
            .find(|status| status.id == "phoenix.test.a_rollback_cleanup")
            .unwrap();
        assert_eq!(status.state, PluginState::Stopped);
        assert!(status
            .failure_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("rollback close failed")));
    }

    #[tokio::test]
    async fn all_settings_are_preflighted_before_any_plugin_activates() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut host = PluginHost::new();
        let config = BTreeMap::from([
            (
                "core".into(),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    ..Default::default()
                },
            ),
            (
                "phoenix.test.settings".into(),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    settings: json!({"wrong": "value"}),
                    ..Default::default()
                },
            ),
        ]);
        let result = host
            .mount(
                vec![
                    plugin("core", &[], order.clone(), false),
                    Arc::new(SettingsValidationPlugin),
                ],
                &config,
            )
            .await;
        assert!(matches!(result, Err(PluginError::Activation { .. })));
        assert!(order.lock().unwrap().is_empty());
        assert!(host.active.is_empty());
        assert!(host.statuses().iter().any(|status| {
            status.id == "phoenix.test.settings" && status.state == PluginState::Failed
        }));
    }

    #[tokio::test]
    async fn shared_service_plugin_registers_one_hosted_service_and_reports_health() {
        let plugin = SharedServicePlugin::new(
            "phoenix.test.memory",
            "1.0.0",
            "memory",
            "test",
            "phoenix.test.memory.service",
            Arc::new("same-instance".to_string()),
        )
        .unwrap();
        let mut set = PluginSet::new();
        set.register(Arc::new(plugin)).unwrap();
        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        set.configure("phoenix.test.memory", activation).unwrap();

        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();
        let service = host
            .service::<String>("phoenix.test.memory.service")
            .unwrap();
        assert_eq!(service.as_str(), "same-instance");
        assert_eq!(
            host.health().await,
            vec![PluginHealth {
                id: "phoenix.test.memory".into(),
                healthy: true,
                message: None,
            }]
        );
        assert_eq!(
            host.health_checker().check().await,
            vec![PluginHealth {
                id: "phoenix.test.memory".into(),
                healthy: true,
                message: None,
            }]
        );
        host.shutdown().await.unwrap();
    }

    struct ServiceProbePlugin {
        manifest: PluginManifest,
        observed: Arc<Mutex<Option<Result<u32, PluginError>>>>,
    }

    #[async_trait]
    impl PhoenixPlugin for ServiceProbePlugin {
        fn manifest(&self) -> PluginManifest {
            self.manifest.clone()
        }

        async fn activate(&self, context: PluginContext) -> Result<(), String> {
            let observed = context
                .service::<u32>("test.host.shared")
                .map(|value| *value);
            *self
                .observed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(observed);
            Ok(())
        }
    }

    fn probe_plugin(
        id: &str,
        observed: Arc<Mutex<Option<Result<u32, PluginError>>>>,
    ) -> Arc<dyn PhoenixPlugin> {
        Arc::new(ServiceProbePlugin {
            manifest: PluginManifest::new(id, "1.0.0"),
            observed,
        })
    }

    #[tokio::test]
    async fn host_registered_services_resolve_only_for_plugins_granted_access(
    ) -> Result<(), PluginError> {
        let mut host = PluginHost::new();
        host.register_service("test.host.shared", Arc::new(7_u32))?;

        let granted = Arc::new(Mutex::new(None));
        let denied = Arc::new(Mutex::new(None));
        let config = BTreeMap::from([(
            "test.probe.granted".to_string(),
            PluginActivation {
                accessible_services: BTreeSet::from(["test.host.shared".to_string()]),
                ..PluginActivation::default()
            },
        )]);
        host.mount(
            vec![
                probe_plugin("test.probe.granted", granted.clone()),
                probe_plugin("test.probe.denied", denied.clone()),
            ],
            &config,
        )
        .await?;

        let granted = granted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        assert!(matches!(granted, Some(Ok(7))));
        let denied = denied
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        assert!(matches!(
            denied,
            Some(Err(PluginError::ServiceAccessDenied { .. }))
        ));
        Ok(())
    }

    #[test]
    fn host_registered_services_reject_duplicates_and_disappear_with_the_host(
    ) -> Result<(), PluginError> {
        let host = PluginHost::new();
        host.register_service("test.host.value", Arc::new(1_u32))?;
        assert!(matches!(
            host.register_service("test.host.value", Arc::new(2_u32)),
            Err(PluginError::DuplicateService { .. })
        ));
        // The same name with a different type is a distinct service entry.
        host.register_service("test.host.value", Arc::new("text".to_string()))?;
        assert_eq!(*host.service::<u32>("test.host.value")?, 1);
        assert_eq!(host.service::<String>("test.host.value")?.as_str(), "text");

        let services = host.services.clone();
        drop(host);
        assert!(services
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values
            .is_empty());
        Ok(())
    }

    struct StuckHealthPlugin;

    #[async_trait]
    impl PhoenixPlugin for StuckHealthPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new("phoenix.test.stuck_health", "1.0.0")
        }

        async fn activate(&self, _context: PluginContext) -> Result<(), String> {
            Ok(())
        }

        async fn health_check(&self) -> Result<(), String> {
            std::future::pending::<Result<(), String>>().await
        }
    }

    #[tokio::test]
    async fn plugin_health_checks_are_bounded_and_zero_deadlines_are_rejected() {
        let checker = PluginHealthChecker {
            plugins: vec![(
                "phoenix.test.stuck_health".into(),
                Arc::new(StuckHealthPlugin),
            )],
            external_transports: Vec::new(),
            seam_inventory: Vec::new(),
            timeout: std::time::Duration::from_millis(1),
        };
        let result = checker.check().await;
        assert_eq!(result.len(), 1);
        assert!(!result[0].healthy);
        assert!(result[0]
            .message
            .as_deref()
            .is_some_and(|message| message.contains("health check exceeded")));
        assert!(PluginHealthChecker::default()
            .with_timeout(std::time::Duration::ZERO)
            .is_err());
    }

    struct PanickingHealthPlugin;

    #[async_trait]
    impl PhoenixPlugin for PanickingHealthPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest::new("phoenix.test.panicking_health", "1.0.0")
        }

        async fn activate(&self, _context: PluginContext) -> Result<(), String> {
            Ok(())
        }

        async fn health_check(&self) -> Result<(), String> {
            panic!("health check failure")
        }
    }

    #[tokio::test]
    async fn a_panicking_plugin_health_check_is_isolated() {
        let checker = PluginHealthChecker {
            plugins: vec![(
                "phoenix.test.panicking_health".into(),
                Arc::new(PanickingHealthPlugin),
            )],
            ..Default::default()
        };
        assert_eq!(
            checker.check().await,
            vec![PluginHealth {
                id: "phoenix.test.panicking_health".into(),
                healthy: false,
                message: Some("health check panicked".into()),
            }]
        );
    }

    struct EchoTool;
    #[async_trait]
    impl PhoenixTool for EchoTool {
        fn plugin_id(&self) -> &'static str {
            "tools.echo"
        }
        fn spec(&self) -> ToolSpec {
            ToolSpec::new(
                "echo",
                "test tool",
                json!({"type":"object"}),
                RiskLevel::ReadOnly,
            )
        }
        async fn execute(&self, _arguments: &Value) -> ToolOutput {
            ToolOutput::ok("ok")
        }
    }

    struct ToolContributionPlugin;
    #[async_trait]
    impl PhoenixPlugin for ToolContributionPlugin {
        fn manifest(&self) -> PluginManifest {
            let mut manifest = PluginManifest::new("tools.echo", "1.0.0");
            manifest
                .requested_permissions
                .insert("tools.register".into());
            manifest.capabilities.push("tool.echo".into());
            manifest
        }
        async fn activate(&self, context: PluginContext) -> Result<(), String> {
            context
                .register_tool(Arc::new(EchoTool))
                .map_err(|error| error.to_string())
        }
    }

    #[tokio::test]
    async fn dependencies_mount_first_services_are_scoped_and_unmount_reverses_order() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let plugins = vec![
            plugin("app", &["core"], order.clone(), false),
            plugin("core", &[], order.clone(), false),
        ];
        let config = BTreeMap::from([
            (
                "core".into(),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    ..Default::default()
                },
            ),
            (
                "app".into(),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    accessible_services: BTreeSet::from(["test.value.core".into()]),
                    ..Default::default()
                },
            ),
        ]);
        let mut host = PluginHost::new();
        host.mount(plugins, &config).await.unwrap();
        assert_eq!(*order.lock().unwrap(), ["+core", "+app"]);
        assert!(host
            .statuses()
            .iter()
            .all(|s| s.state == PluginState::Active));
        host.shutdown().await.unwrap();
        assert_eq!(*order.lock().unwrap(), ["+core", "+app", "-app", "-core"]);
        assert!(host
            .statuses()
            .iter()
            .all(|s| s.state == PluginState::Stopped));
    }

    #[tokio::test]
    async fn an_additional_plugin_uses_active_dependencies_and_the_shared_lifecycle() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut host = PluginHost::new();
        host.mount(
            vec![plugin("core", &[], order.clone(), false)],
            &BTreeMap::from([(
                "core".into(),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    ..Default::default()
                },
            )]),
        )
        .await
        .unwrap();

        host.mount_additional(
            plugin("app", &["core"], order.clone(), false),
            PluginActivation {
                grants: BTreeSet::from(["services.register".into()]),
                accessible_services: BTreeSet::from(["test.value.core".into()]),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        assert_eq!(*order.lock().unwrap(), ["+core", "+app"]);
        assert_eq!(
            host.service::<String>("test.value.app").unwrap().as_str(),
            "app"
        );
        assert_eq!(host.statuses().len(), 2);
        assert!(host
            .statuses()
            .iter()
            .all(|status| status.state == PluginState::Active));

        host.shutdown().await.unwrap();
        assert_eq!(*order.lock().unwrap(), ["+core", "+app", "-app", "-core"]);
    }

    #[tokio::test]
    async fn an_additional_plugin_contributes_routes_to_the_existing_host() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut host = PluginHost::new();
        host.mount(
            vec![plugin("core", &[], order.clone(), false)],
            &BTreeMap::from([(
                "core".into(),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    ..Default::default()
                },
            )]),
        )
        .await
        .unwrap();

        host.mount_additional(
            Arc::new(RouteContributionPlugin {
                id: "phoenix.test.late_surface",
                namespace: "/api/plugins/phoenix.test.late_surface/v1",
            }),
            PluginActivation {
                grants: BTreeSet::from(["routes.register".into()]),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let contributions = host.route_contributions();
        assert_eq!(contributions.len(), 1);
        assert_eq!(contributions[0].plugin_id(), "phoenix.test.late_surface");
        host.shutdown().await.unwrap();
        assert!(host.route_contributions().is_empty());
    }

    #[tokio::test]
    async fn an_additional_plugin_failure_does_not_unmount_the_existing_host() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut host = PluginHost::new();
        host.mount(
            vec![plugin("core", &[], order.clone(), false)],
            &BTreeMap::from([(
                "core".into(),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    ..Default::default()
                },
            )]),
        )
        .await
        .unwrap();

        let error = host
            .mount_additional(
                plugin("late.failure", &[], order.clone(), true),
                PluginActivation {
                    grants: BTreeSet::from(["services.register".into()]),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();

        assert!(matches!(error, PluginError::Activation { .. }));
        assert_eq!(host.statuses()[0].state, PluginState::Active);
        assert_eq!(host.statuses()[1].state, PluginState::Failed);
        assert_eq!(
            host.service::<String>("test.value.core").unwrap().as_str(),
            "core"
        );
        host.shutdown().await.unwrap();
        assert_eq!(
            *order.lock().unwrap(),
            ["+core", "+late.failure", "-late.failure", "-core"]
        );
    }

    #[tokio::test]
    async fn activation_failure_rolls_back_prior_plugins_and_services() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let plugins = vec![
            plugin("core", &[], order.clone(), false),
            plugin("bad", &["core"], order.clone(), true),
        ];
        let grants = || BTreeSet::from(["services.register".into()]);
        let config = BTreeMap::from([
            (
                "core".into(),
                PluginActivation {
                    grants: grants(),
                    ..Default::default()
                },
            ),
            (
                "bad".into(),
                PluginActivation {
                    grants: grants(),
                    ..Default::default()
                },
            ),
        ]);
        let mut host = PluginHost::new();
        let error = host.mount(plugins, &config).await.unwrap_err();
        assert!(matches!(error, PluginError::Activation { .. }));
        assert!(host.active.is_empty());
        assert_eq!(*order.lock().unwrap(), ["+core", "+bad", "-bad", "-core"]);
        assert!(host.services.read().unwrap().values.is_empty());
    }

    #[tokio::test]
    async fn refuses_ungranted_permissions_and_dependency_cycles_before_activation() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let needs_permission = plugin("needs.permission", &[], order.clone(), false);
        let mut config = BTreeMap::new();
        config.insert("needs.permission".into(), PluginActivation::default());
        let mut host = PluginHost::new();
        assert!(matches!(
            host.mount(vec![needs_permission], &config).await,
            Err(PluginError::PermissionDenied { .. })
        ));
        assert!(order.lock().unwrap().is_empty());

        let a = plugin("cycle.a", &["cycle.b"], order.clone(), false);
        let b = plugin("cycle.b", &["cycle.a"], order.clone(), false);
        let grants = BTreeSet::from(["services.register".into()]);
        let config = BTreeMap::from([
            (
                "cycle.a".into(),
                PluginActivation {
                    grants: grants.clone(),
                    ..Default::default()
                },
            ),
            (
                "cycle.b".into(),
                PluginActivation {
                    grants,
                    ..Default::default()
                },
            ),
        ]);
        assert!(matches!(
            host.mount(vec![a, b], &config).await,
            Err(PluginError::DependencyCycle(_))
        ));
        assert!(order.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn plugins_can_contribute_policy_described_tools_and_host_unloads_them() {
        let mut host = PluginHost::new();
        let config = BTreeMap::from([(
            "tools.echo".into(),
            PluginActivation {
                grants: BTreeSet::from(["tools.register".into()]),
                ..Default::default()
            },
        )]);
        host.mount(vec![Arc::new(ToolContributionPlugin)], &config)
            .await
            .unwrap();
        assert_eq!(host.tools().len(), 1);
        assert_eq!(host.tools()[0].plugin_id(), "tools.echo");
        host.shutdown().await.unwrap();
        assert!(host.tools().is_empty());
    }

    #[tokio::test]
    async fn unknown_plugin_configuration_is_rejected() {
        let mut host = PluginHost::new();
        let config = BTreeMap::from([("typo.plugin".into(), PluginActivation::default())]);
        assert!(matches!(
            host.mount(Vec::new(), &config).await,
            Err(PluginError::UnknownPluginConfiguration(id)) if id == "typo.plugin"
        ));
    }

    struct RouteContributionPlugin {
        id: &'static str,
        namespace: &'static str,
    }

    #[async_trait]
    impl PhoenixPlugin for RouteContributionPlugin {
        fn manifest(&self) -> PluginManifest {
            let mut manifest = PluginManifest::new(self.id, "1.0.0");
            manifest
                .requested_permissions
                .insert("routes.register".into());
            manifest
        }
        async fn activate(&self, context: PluginContext) -> Result<(), String> {
            context
                .register_route(self.namespace, format!("router-for-{}", self.id))
                .map_err(|error| error.to_string())
        }
        async fn deactivate(&self) -> Result<(), String> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_route_contribution_is_collected_and_attributed_to_its_plugin() {
        let mut host = PluginHost::new();
        let config = BTreeMap::from([(
            "phoenix.test.surface".into(),
            PluginActivation {
                grants: BTreeSet::from(["routes.register".into()]),
                ..Default::default()
            },
        )]);
        host.mount(
            vec![Arc::new(RouteContributionPlugin {
                id: "phoenix.test.surface",
                namespace: "/api/plugins/phoenix.test.surface/v1",
            })],
            &config,
        )
        .await
        .unwrap();
        let contributions = host.route_contributions();
        assert_eq!(contributions.len(), 1);
        assert_eq!(contributions[0].plugin_id(), "phoenix.test.surface");
        assert_eq!(
            contributions[0].namespace(),
            "/api/plugins/phoenix.test.surface/v1"
        );
        let router = contributions[0]
            .downcast_router::<String>()
            .expect("the contributed router type");
        assert_eq!(router.as_str(), "router-for-phoenix.test.surface");
        host.shutdown().await.unwrap();
        assert!(host.route_contributions().is_empty());
    }

    #[tokio::test]
    async fn a_second_plugin_cannot_claim_the_same_route_namespace() {
        let mut host = PluginHost::new();
        let config = BTreeMap::from([
            (
                "phoenix.test.first".into(),
                PluginActivation {
                    grants: BTreeSet::from(["routes.register".into()]),
                    ..Default::default()
                },
            ),
            (
                "phoenix.test.second".into(),
                PluginActivation {
                    grants: BTreeSet::from(["routes.register".into()]),
                    ..Default::default()
                },
            ),
        ]);
        let error = host
            .mount(
                vec![
                    Arc::new(RouteContributionPlugin {
                        id: "phoenix.test.first",
                        namespace: "/api/plugins/phoenix.test.first/v1",
                    }),
                    Arc::new(RouteContributionPlugin {
                        id: "phoenix.test.second",
                        namespace: "/api/plugins/phoenix.test.first/v1",
                    }),
                ],
                &config,
            )
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("outside its own"),
            "unexpected error: {error}"
        );
        assert!(host.route_contributions().is_empty());
    }

    #[tokio::test]
    async fn a_route_contribution_requires_an_explicit_grant() {
        let mut host = PluginHost::new();
        let error = host
            .mount(
                vec![Arc::new(RouteContributionPlugin {
                    id: "phoenix.test.ungranted",
                    namespace: "/api/plugins/phoenix.test.ungranted/v1",
                })],
                &BTreeMap::new(),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            PluginError::PermissionDenied { permission, .. } if permission == "routes.register"
        ));
    }
}
