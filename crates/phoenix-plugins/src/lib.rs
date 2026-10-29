//! Phoenix's in-process plugin lifecycle and typed service extension points.
//!
//! Plugins are trusted Rust code linked into the application. Untrusted plugins must use a
//! separately sandboxed transport; this crate deliberately does not load native libraries.
//!
//! The `manifest` module holds the *external* plugin contract: a plugin that runs as its
//! own process, declares what it provides in a `plugin.toml`, and is pinned by SHA-256 when
//! it comes from a catalog. The `host` module starts those processes and proxies their tool
//! calls; the `catalog` module holds the pinned list.

pub mod capability_registry;
pub mod catalog;
pub mod host;
pub mod manifest;

pub use catalog::{
    CATALOG_FILE, Catalog, CatalogError, VerifiedCatalogPlugin, default_catalog_path, load_catalog,
};
// The capability registry has its own error type. It is reached through the module path so
// that the crate root's `RegistryError` stays the declarative package registry's.
pub use capability_registry::{CapabilityRegistry, Provider};
pub use host::{
    CALL_TIMEOUT, ExternalPluginHost, HOST_PROTOCOL_VERSION, HostError, HostedPlugin, HostedTool,
    MAX_HOSTED_TOOL_OUTPUT_BYTES, MAX_HOSTED_TOOLS, MAX_PLUGIN_STDERR_CHUNK_BYTES,
    MAX_PROTOCOL_FRAME_BYTES, PluginTransport, StdioTransport,
    default_plugin_directory,
};
pub use manifest::{
    CatalogEntry, ExternalPluginManifest, ExternalTool, KNOWN_PERMISSIONS, MANIFEST_FILE,
    ManifestError, PluginDiscoveryIssue, SUPPORTED_API_VERSION as EXTERNAL_API_VERSION,
    check_pin, discover, discover_report, hash_directory, load_manifest,
    validate_manifest as validate_external_manifest,
};

use std::{
    any::{Any, TypeId},
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, RwLock},
};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub mod declarative;
pub mod registry;

pub use declarative::DeclarativePlugin;
pub use registry::{
    DeclarativeTool, InstalledPackage, PackageManifest, Registry, RegistryError, RegistryState,
    ToolKind,
};

pub const PLUGIN_API_VERSION: u32 = 1;

/// Stable capability family used to organize plugins in inventories and operator surfaces.
/// This is metadata only: it does not grant permissions or change plugin execution policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginCategory {
    pub category: String,
    pub subcategory: String,
}

impl PluginCategory {
    pub fn new(category: impl Into<String>, subcategory: impl Into<String>) -> Self {
        Self {
            category: category.into(),
            subcategory: subcategory.into(),
        }
    }
}

/// Parse a risk class name into its typed form.
pub fn risk_level(value: &str) -> Option<phoenix_core::RiskLevel> {
    match value {
        "read_only" => Some(phoenix_core::RiskLevel::ReadOnly),
        "mutating" => Some(phoenix_core::RiskLevel::Mutating),
        "destructive" => Some(phoenix_core::RiskLevel::Destructive),
        "external" => Some(phoenix_core::RiskLevel::External),
        "privileged" => Some(phoenix_core::RiskLevel::Privileged),
        _ => None,
    }
}

#[async_trait]
pub trait PhoenixTool: Send + Sync {
    fn plugin_id(&self) -> &str;
    fn spec(&self) -> phoenix_core::ToolSpec;
    async fn execute(&self, arguments: &Value) -> phoenix_core::ToolOutput;

    /// Execute with authenticated invocation metadata supplied by Phoenix's tool runtime.
    /// Existing plugins remain source-compatible; context-aware plugins can override this
    /// method to bind durable work to its trusted owner, thread, run, and provider call.
    async fn execute_with_context(
        &self,
        arguments: &Value,
        _context: &PhoenixToolContext,
    ) -> phoenix_core::ToolOutput {
        self.execute(arguments).await
    }
}

/// Trusted runtime context for a plugin tool call. These values come from the agent runtime,
/// not from model-controlled JSON arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PhoenixToolContext {
    /// Authenticated owner chosen by the API/runtime.
    pub owner_id: Option<String>,
    /// Parent conversation, when the call belongs to a thread.
    pub thread_id: Option<phoenix_core::ThreadId>,
    /// Parent run, when the call belongs to an agent execution.
    pub run_id: Option<phoenix_core::RunId>,
    /// Provider call identifier used for correlation and idempotency.
    pub call_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Stable reverse-domain or namespaced ID, for example `phoenix.tools.filesystem`.
    pub id: String,
    pub version: String,
    pub api_version: u32,
    /// Optional, additive taxonomy metadata. Older manifests remain valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<PluginCategory>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub requested_permissions: BTreeSet<String>,
}

/// A reusable plugin adapter for a domain service that already has a concrete implementation.
///
/// This lets Phoenix expose existing services (memory, bot catalogs, schedulers, repositories,
/// and similar capabilities) through the same dependency, permission, configuration, status,
/// and shutdown boundary as tool plugins. It deliberately does not create a second service or
/// persistence layer: callers pass the existing shared service instance.
pub struct SharedServicePlugin<T> {
    manifest: PluginManifest,
    service_name: String,
    service: Arc<T>,
}

impl<T> SharedServicePlugin<T>
where
    T: Any + Send + Sync + 'static,
{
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
        manifest.capabilities.push(format!("service.{service_name}"));
        manifest.requested_permissions.insert("services.register".into());
        Ok(Self {
            manifest,
            service_name,
            service,
        })
    }

    /// Declare a hard dependency that must be active before this service plugin starts.
    pub fn depends_on(mut self, plugin_id: impl Into<String>) -> Self {
        self.manifest.dependencies.push(plugin_id.into());
        self
    }

    /// Add a stable capability label for inventory and operator surfaces.
    pub fn provides(mut self, capability: impl Into<String>) -> Self {
        self.manifest.capabilities.push(capability.into());
        self
    }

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
        if settings.as_object().is_some_and(|object| object.is_empty()) {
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

impl PluginManifest {
    pub fn new(id: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            api_version: PLUGIN_API_VERSION,
            category: None,
            dependencies: Vec::new(),
            capabilities: Vec::new(),
            requested_permissions: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PluginActivation {
    pub enabled: bool,
    pub order: i32,
    pub grants: BTreeSet<String>,
    pub accessible_services: BTreeSet<String>,
    pub settings: Value,
}

impl Default for PluginActivation {
    fn default() -> Self {
        Self {
            enabled: true,
            order: 0,
            grants: BTreeSet::new(),
            accessible_services: BTreeSet::new(),
            settings: Value::Object(Default::default()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PluginStatus {
    pub id: String,
    pub version: String,
    pub category: Option<PluginCategory>,
    pub dependencies: Vec<String>,
    pub capabilities: Vec<String>,
    pub requested_permissions: Vec<String>,
    pub granted_permissions: Vec<String>,
    pub state: PluginState,
    pub failure_reason: Option<String>,
}

/// Point-in-time health of one active plugin. Health failures are reported to operators; they do
/// not silently unmount a capability or change its grants. Recovery policy stays with the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginHealth {
    pub id: String,
    pub healthy: bool,
    pub message: Option<String>,
}

/// Default maximum time allowed for one plugin health check.
pub const DEFAULT_PLUGIN_HEALTH_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(5);

/// A reusable view over the active plugin instances for health endpoints and operators.
///
/// The checker holds the active instances, not a copy of their health result, so each call
/// observes current plugin state. It does not change activation, permissions, or routing.
#[derive(Clone)]
pub struct PluginHealthChecker {
    plugins: Vec<(String, Arc<dyn PhoenixPlugin>)>,
    external_transports: Vec<(String, Arc<dyn PluginTransport>)>,
    timeout: std::time::Duration,
}

impl Default for PluginHealthChecker {
    fn default() -> Self {
        Self {
            plugins: Vec::new(),
            external_transports: Vec::new(),
            timeout: DEFAULT_PLUGIN_HEALTH_TIMEOUT,
        }
    }
}

impl PluginHealthChecker {
    /// Set a positive per-plugin deadline for live health checks.
    pub fn with_timeout(mut self, timeout: std::time::Duration) -> Result<Self, PluginError> {
        if timeout.is_zero() {
            return Err(PluginError::InvalidHealthTimeout);
        }
        self.timeout = timeout;
        Ok(self)
    }

    /// Combine health probes captured from multiple lifecycle hosts. The stricter timeout
    /// applies to the combined snapshot so composition cannot silently loosen a deadline.
    pub fn merge(mut self, other: Self) -> Self {
        self.plugins.extend(other.plugins);
        self.external_transports.extend(other.external_transports);
        self.timeout = self.timeout.min(other.timeout);
        self
    }

    pub(crate) fn with_external_transports(
        mut self,
        transports: Vec<(String, Arc<dyn PluginTransport>)>,
    ) -> Self {
        self.external_transports = transports;
        self
    }

    /// Check every plugin that was active when this checker was created.
    pub async fn check(&self) -> Vec<PluginHealth> {
        use futures_util::FutureExt;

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
                        message: Some(format!(
                            "health check exceeded {} ms",
                            timeout.as_millis()
                        )),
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
        let external_checks = self.external_transports.iter().map(|(plugin_id, transport)| {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginState {
    Active,
    Disabled,
    Failed,
    Stopped,
}

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("invalid plugin manifest: {0}")]
    InvalidManifest(String),
    #[error("plugin health-check timeout must be greater than zero")]
    InvalidHealthTimeout,
    #[error("duplicate plugin ID `{0}`")]
    DuplicatePlugin(String),
    #[error("configuration refers to unavailable plugin `{0}`")]
    UnknownPluginConfiguration(String),
    #[error("plugin `{plugin}` depends on unavailable or disabled plugin `{dependency}`")]
    MissingDependency { plugin: String, dependency: String },
    #[error("plugin dependency cycle includes `{0}`")]
    DependencyCycle(String),
    #[error("plugin `{plugin}` requested ungranted permission `{permission}`")]
    PermissionDenied { plugin: String, permission: String },
    #[error("plugin `{plugin}` cannot access service `{service}` without an explicit grant")]
    ServiceAccessDenied { plugin: String, service: String },
    #[error("service `{service}` is already registered by `{owner}`")]
    DuplicateService { service: String, owner: String },
    #[error("tool `{0}` is already registered")]
    DuplicateTool(String),
    #[error("service `{service}` does not exist")]
    MissingService { service: String },
    #[error("service `{service}` has a different concrete type")]
    ServiceTypeMismatch { service: String },
    #[error("plugin `{plugin}` activation failed: {message}")]
    Activation { plugin: String, message: String },
    #[error("plugin `{plugin}` shutdown failed: {message}")]
    Shutdown { plugin: String, message: String },
}

#[async_trait]
pub trait PhoenixPlugin: Send + Sync {
    fn manifest(&self) -> PluginManifest;

    /// Validate plugin-owned settings before activation can cause side effects.
    fn validate_settings(&self, _settings: &Value) -> Result<(), String> {
        Ok(())
    }

    /// Register services and hooks only. Heavy work belongs behind bounded, lazy operations.
    async fn activate(&self, context: PluginContext) -> Result<(), String>;

    /// Report plugin-local health without changing activation state or execution permissions.
    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        Ok(())
    }
}

type ErasedService = Arc<dyn Any + Send + Sync>;
type ServiceKey = (String, TypeId);

#[derive(Default)]
struct ServiceStore {
    values: HashMap<ServiceKey, (String, ErasedService)>,
}

/// Plugin-scoped registration access. Each registration is attributed to its owner and removed
/// automatically when startup rolls back or the host shuts down.
#[derive(Clone)]
pub struct PluginContext {
    owner: String,
    grants: Arc<BTreeSet<String>>,
    accessible_services: Arc<BTreeSet<String>>,
    settings: Arc<Value>,
    services: Arc<RwLock<ServiceStore>>,
    tools: Arc<RwLock<HashMap<String, (String, Arc<dyn PhoenixTool>)>>>,
}

impl PluginContext {
    pub fn plugin_id(&self) -> &str {
        &self.owner
    }

    pub fn has_permission(&self, permission: &str) -> bool {
        self.grants.contains(permission)
    }

    /// Opaque, validated operator settings for this plugin. The plugin owns interpretation and
    /// should deserialize into its own versioned settings type before performing side effects.
    pub fn settings(&self) -> &Value {
        &self.settings
    }

    pub fn register_service<T: Any + Send + Sync>(
        &self,
        name: impl Into<String>,
        service: Arc<T>,
    ) -> Result<(), PluginError> {
        if !self.has_permission("services.register") {
            return Err(PluginError::PermissionDenied {
                plugin: self.owner.clone(),
                permission: "services.register".into(),
            });
        }
        let name = name.into();
        validate_service_name(&name)?;
        let key = (name.clone(), TypeId::of::<T>());
        let mut store = self.services.write().unwrap_or_else(|e| e.into_inner());
        if let Some((owner, _)) = store.values.get(&key) {
            return Err(PluginError::DuplicateService {
                service: name,
                owner: owner.clone(),
            });
        }
        store.values.insert(key, (self.owner.clone(), service));
        Ok(())
    }

    pub fn register_tool(&self, tool: Arc<dyn PhoenixTool>) -> Result<(), PluginError> {
        if !self.has_permission("tools.register") {
            return Err(PluginError::PermissionDenied {
                plugin: self.owner.clone(),
                permission: "tools.register".into(),
            });
        }
        let spec = tool.spec();
        validate_tool_spec(&spec)?;
        if tool.plugin_id() != self.owner {
            return Err(PluginError::InvalidManifest(format!(
                "tool `{}` claims owner `{}` but was registered by `{}`",
                spec.name,
                tool.plugin_id(),
                self.owner
            )));
        }
        let mut tools = self.tools.write().unwrap_or_else(|e| e.into_inner());
        if tools.contains_key(&spec.name) {
            return Err(PluginError::DuplicateTool(spec.name));
        }
        tools.insert(spec.name, (self.owner.clone(), tool));
        Ok(())
    }

    /// Build a context for a test, with no services and the given grants.
    #[doc(hidden)]
    pub fn for_test(owner: impl Into<String>, grants: BTreeSet<String>) -> Self {
        Self {
            owner: owner.into(),
            grants: Arc::new(grants),
            accessible_services: Arc::new(BTreeSet::new()),
            settings: Arc::new(Value::Object(Default::default())),
            services: Arc::new(RwLock::new(ServiceStore::default())),
            tools: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// The names of the tools registered through this context.
    #[doc(hidden)]
    pub fn tool_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    }

    pub fn service<T: Any + Send + Sync>(&self, name: &str) -> Result<Arc<T>, PluginError> {
        if !self.accessible_services.contains(name) {
            return Err(PluginError::ServiceAccessDenied {
                plugin: self.owner.clone(),
                service: name.into(),
            });
        }
        let store = self.services.read().unwrap_or_else(|e| e.into_inner());
        let Some((_, service)) = store.values.get(&(name.into(), TypeId::of::<T>())) else {
            let exists = store
                .values
                .keys()
                .any(|(registered, _)| registered == name);
            return Err(if exists {
                PluginError::ServiceTypeMismatch {
                    service: name.into(),
                }
            } else {
                PluginError::MissingService {
                    service: name.into(),
                }
            });
        };
        Arc::downcast::<T>(service.clone()).map_err(|_| PluginError::ServiceTypeMismatch {
            service: name.into(),
        })
    }
}

/// Deterministic in-process plugin host. It validates all declarations before running any
/// plugin code, then activates dependencies first and rolls back registrations on failure.
pub struct PluginHost {
    services: Arc<RwLock<ServiceStore>>,
    tools: Arc<RwLock<HashMap<String, (String, Arc<dyn PhoenixTool>)>>>,
    active: Vec<ActivePlugin>,
    statuses: Vec<PluginStatus>,
}

/// A validated composition unit for one application boundary (for example, an agent runtime,
/// memory subsystem, or tool category). Build sets in one place, then let `PluginHost` own the
/// single activation and shutdown lifecycle for the application.
#[derive(Default)]
pub struct PluginSet {
    plugins: Vec<Arc<dyn PhoenixPlugin>>,
    ids: BTreeSet<String>,
    activation: BTreeMap<String, PluginActivation>,
}

impl PluginSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a plugin after validating its stable manifest and preventing duplicate identities.
    pub fn register(&mut self, plugin: Arc<dyn PhoenixPlugin>) -> Result<(), PluginError> {
        let manifest = plugin.manifest();
        validate_manifest(&manifest)?;
        if !self.ids.insert(manifest.id.clone()) {
            return Err(PluginError::DuplicatePlugin(manifest.id));
        }
        self.plugins.push(plugin);
        Ok(())
    }

    pub fn contains(&self, plugin_id: &str) -> bool {
        self.ids.contains(plugin_id)
    }

    /// Set explicit activation, grants, accessible services and settings for a registered plugin.
    pub fn configure(
        &mut self,
        plugin_id: &str,
        activation: PluginActivation,
    ) -> Result<(), PluginError> {
        if !self.ids.contains(plugin_id) {
            return Err(PluginError::UnknownPluginConfiguration(plugin_id.to_owned()));
        }
        self.activation.insert(plugin_id.to_owned(), activation);
        Ok(())
    }

    /// Inspect stable manifests before activation for diagnostics and operator inventory.
    pub fn manifests(&self) -> Vec<PluginManifest> {
        self.plugins.iter().map(|plugin| plugin.manifest()).collect()
    }

    /// Activate this complete composition through the host's normal dependency, permission,
    /// rollback and status logic.
    pub async fn mount(self, host: &mut PluginHost) -> Result<(), PluginError> {
        host.mount(self.plugins, &self.activation).await
    }

    /// Mount a composition using operator configuration assembled by the application. Any
    /// configuration set directly on this builder takes precedence over the supplied map.
    pub async fn mount_with_config(
        self,
        host: &mut PluginHost,
        configuration: &BTreeMap<String, PluginActivation>,
    ) -> Result<(), PluginError> {
        let mut activation = configuration.clone();
        activation.extend(self.activation);
        host.mount(self.plugins, &activation).await
    }
}

struct ActivePlugin {
    plugin: Arc<dyn PhoenixPlugin>,
    manifest: PluginManifest,
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginHost {
    pub fn new() -> Self {
        Self {
            services: Arc::new(RwLock::new(ServiceStore::default())),
            tools: Arc::new(RwLock::new(HashMap::new())),
            active: Vec::new(),
            statuses: Vec::new(),
        }
    }

    pub async fn mount(
        &mut self,
        plugins: Vec<Arc<dyn PhoenixPlugin>>,
        config: &BTreeMap<String, PluginActivation>,
    ) -> Result<(), PluginError> {
        if !self.active.is_empty() {
            return Err(PluginError::InvalidManifest(
                "plugin host is already mounted".into(),
            ));
        }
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
        if let Some(unknown) = config.keys().find(|id| !declared.contains_key(*id)) {
            return Err(PluginError::UnknownPluginConfiguration(unknown.clone()));
        }

        let enabled = declared
            .keys()
            .filter(|id| config.get(*id).is_none_or(|cfg| cfg.enabled))
            .cloned()
            .collect::<BTreeSet<_>>();
        for id in &enabled {
            let (_, manifest) = &declared[id];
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
        let order = activation_order(&declared, &enabled, config)?;
        self.statuses = declared
            .iter()
            .map(|(id, (_, manifest))| PluginStatus {
                id: id.clone(),
                version: manifest.version.clone(),
                category: manifest.category.clone(),
                dependencies: manifest.dependencies.clone(),
                capabilities: manifest.capabilities.clone(),
                requested_permissions: manifest
                    .requested_permissions
                    .iter()
                    .cloned()
                    .collect(),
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

        // Validate every enabled plugin's configuration before the first activation.
        // This avoids transient external side effects when a later plugin has invalid
        // settings and makes startup preflight deterministic for the entire composition.
        for id in &order {
            let (plugin, _) = &declared[id];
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
            let (plugin, manifest) = declared[&id].clone();
            let activation = config.get(&id).cloned().unwrap_or_default();
            let context = PluginContext {
                owner: id.clone(),
                grants: Arc::new(activation.grants),
                accessible_services: Arc::new(activation.accessible_services),
                settings: Arc::new(activation.settings),
                services: self.services.clone(),
                tools: self.tools.clone(),
            };
            if let Err(message) = plugin.activate(context).await {
                self.remove_services(&id);
                let mut reported_message = message.clone();
                if let Err(cleanup_error) = plugin.deactivate().await {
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
            self.statuses.iter_mut().find(|s| s.id == id).unwrap().state = PluginState::Active;
            self.active.push(ActivePlugin { plugin, manifest });
        }
        Ok(())
    }

    pub fn statuses(&self) -> &[PluginStatus] {
        &self.statuses
    }

    /// Retrieve a registered service from trusted application composition code. Plugin-to-plugin
    /// access must still go through `PluginContext::service`, which enforces the consumer's
    /// explicit `accessible_services` grant.
    pub fn service<T: Any + Send + Sync>(&self, name: &str) -> Result<Arc<T>, PluginError> {
        let store = self.services.read().unwrap_or_else(|error| error.into_inner());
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

    /// Query all active plugins for a diagnostic health result.
    pub async fn health(&self) -> Vec<PluginHealth> {
        self.health_checker().check().await
    }

    /// Create a checker that can perform live health checks without borrowing the host.
    /// The checker includes only plugins active at the time it is created.
    pub fn health_checker(&self) -> PluginHealthChecker {
        PluginHealthChecker {
            plugins: self
                .active
                .iter()
                .map(|active| (active.manifest.id.clone(), active.plugin.clone()))
                .collect(),
            external_transports: Vec::new(),
            timeout: DEFAULT_PLUGIN_HEALTH_TIMEOUT,
        }
    }

    pub fn tools(&self) -> Vec<Arc<dyn PhoenixTool>> {
        self.tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|(_, tool)| tool.clone())
            .collect()
    }

    pub async fn shutdown(&mut self) -> Result<(), PluginError> {
        let mut first_error = None;
        while let Some(active) = self.active.pop() {
            self.remove_services(&active.manifest.id);
            let shutdown_failure = active.plugin.deactivate().await.err();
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

    fn remove_services(&self, owner: &str) {
        self.services
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .values
            .retain(|_, (registered_by, _)| registered_by != owner);
        self.tools
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, (registered_by, _)| registered_by != owner);
    }

    async fn rollback(&mut self) {
        while let Some(active) = self.active.pop() {
            self.remove_services(&active.manifest.id);
            let shutdown_failure = active.plugin.deactivate().await.err();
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

fn validate_manifest(manifest: &PluginManifest) -> Result<(), PluginError> {
    if !is_valid_plugin_id(&manifest.id) {
        return Err(PluginError::InvalidManifest(format!(
            "invalid plugin id `{}`",
            manifest.id
        )));
    }
    if manifest.version.is_empty() || manifest.version.len() > 64 {
        return Err(PluginError::InvalidManifest(format!(
            "invalid version for `{}`",
            manifest.id
        )));
    }
    if manifest.api_version != PLUGIN_API_VERSION {
        return Err(PluginError::InvalidManifest(format!(
            "plugin `{}` API version {} is incompatible with host API {}",
            manifest.id, manifest.api_version, PLUGIN_API_VERSION
        )));
    }
    if let Some(category) = &manifest.category {
        for (field, value) in [
            ("category", category.category.as_str()),
            ("subcategory", category.subcategory.as_str()),
        ] {
            if value.is_empty()
                || value.len() > 64
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
            {
                return Err(PluginError::InvalidManifest(format!(
                    "plugin `{}` has an invalid {field}; use 1..=64 lowercase ASCII letters, digits, or underscores",
                    manifest.id
                )));
            }
        }
    }
    let unique = manifest.dependencies.iter().collect::<BTreeSet<_>>();
    if unique.len() != manifest.dependencies.len() || unique.contains(&&manifest.id) {
        return Err(PluginError::InvalidManifest(format!(
            "invalid dependencies for `{}`",
            manifest.id
        )));
    }
    if let Some(dependency) = manifest
        .dependencies
        .iter()
        .find(|dependency| !is_valid_plugin_id(dependency))
    {
        return Err(PluginError::InvalidManifest(format!(
            "plugin `{}` declares malformed dependency id `{dependency}`",
            manifest.id
        )));
    }
    Ok(())
}

/// Plugin identities and dependency references share one stable, case-sensitive syntax.
/// Keeping the check centralized prevents manifests from being accepted by the builder and
/// then interpreted differently during dependency resolution.
/// Return whether an ID follows Phoenix's stable, case-sensitive plugin identity syntax.
///
/// API surfaces and other host-owned registries should use this function rather than
/// reimplementing the grammar, so an identity has the same meaning at every boundary.
pub fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || byte == b'-'
                        || byte == b'_'
                })
        })
}

fn validate_service_name(name: &str) -> Result<(), PluginError> {
    if name.is_empty() || name.len() > 128 || name.contains(char::is_whitespace) {
        return Err(PluginError::InvalidManifest(format!(
            "invalid service name `{name}`"
        )));
    }
    Ok(())
}

fn validate_tool_spec(spec: &phoenix_core::ToolSpec) -> Result<(), PluginError> {
    if spec.name.is_empty()
        || spec.name.len() > 128
        || !spec
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(PluginError::InvalidManifest(format!(
            "invalid tool name `{}`",
            spec.name
        )));
    }
    if spec.timeout_ms == 0 || spec.timeout_ms > 10 * 60 * 1000 {
        return Err(PluginError::InvalidManifest(format!(
            "tool `{}` timeout is outside 1..=600000 ms",
            spec.name
        )));
    }
    if spec.max_output_bytes == 0 || spec.max_output_bytes > 4 * 1024 * 1024 {
        return Err(PluginError::InvalidManifest(format!(
            "tool `{}` output limit is outside 1..=4194304 bytes",
            spec.name
        )));
    }
    if !spec.input_schema.is_object()
        || serde_json::to_vec(&spec.input_schema).map_or(true, |s| s.len() > 64 * 1024)
    {
        return Err(PluginError::InvalidManifest(format!(
            "tool `{}` schema must be an object no larger than 64 KiB",
            spec.name
        )));
    }
    Ok(())
}

fn activation_order(
    declared: &BTreeMap<String, (Arc<dyn PhoenixPlugin>, PluginManifest)>,
    enabled: &BTreeSet<String>,
    config: &BTreeMap<String, PluginActivation>,
) -> Result<Vec<String>, PluginError> {
    let mut candidates = enabled.iter().cloned().collect::<Vec<_>>();
    candidates.sort_by_key(|id| (config.get(id).map_or(0, |c| c.order), id.clone()));
    let mut marks = HashMap::<String, u8>::new();
    let mut output = Vec::new();
    fn visit(
        id: &str,
        declared: &BTreeMap<String, (Arc<dyn PhoenixPlugin>, PluginManifest)>,
        marks: &mut HashMap<String, u8>,
        output: &mut Vec<String>,
    ) -> Result<(), PluginError> {
        match marks.get(id).copied() {
            Some(2) => return Ok(()),
            Some(1) => return Err(PluginError::DependencyCycle(id.into())),
            _ => {}
        }
        marks.insert(id.into(), 1);
        let mut dependencies = declared[id].1.dependencies.clone();
        dependencies.sort();
        for dependency in dependencies {
            visit(&dependency, declared, marks, output)?;
        }
        marks.insert(id.into(), 2);
        output.push(id.into());
        Ok(())
    }
    for id in candidates {
        visit(&id, declared, &mut marks, &mut output)?;
    }
    Ok(output)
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
            if settings.get("required_endpoint").and_then(Value::as_str).is_some() {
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
            .mount(
                vec![Arc::new(SettingsValidationPlugin)],
                &BTreeMap::new(),
            )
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

        assert!(matches!(host.shutdown().await, Err(PluginError::Shutdown { .. })));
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
        fn plugin_id(&self) -> &str {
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
        assert!(
            host.statuses()
                .iter()
                .all(|s| s.state == PluginState::Active)
        );
        host.shutdown().await.unwrap();
        assert_eq!(*order.lock().unwrap(), ["+core", "+app", "-app", "-core"]);
        assert!(
            host.statuses()
                .iter()
                .all(|s| s.state == PluginState::Stopped)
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
}
