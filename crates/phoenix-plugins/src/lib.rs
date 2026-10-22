//! Phoenix's in-process plugin lifecycle and typed service extension points.
//!
//! Plugins are trusted Rust code linked into the application. Untrusted plugins must use a
//! separately sandboxed transport; this crate deliberately does not load native libraries.
//!
//! The `manifest` module holds the *external* plugin contract: a plugin that runs as its
//! own process, declares what it provides in a `plugin.toml`, and is pinned by SHA-256 when
//! it comes from a catalog. The `host` module starts those processes and proxies their tool
//! calls; the `catalog` module holds the pinned list.

pub mod catalog;
pub mod capability_registry;
pub mod host;
pub mod manifest;

pub use catalog::{load_catalog, Catalog, CatalogError, CATALOG_FILE};
// The capability registry has its own error type. It is reached through the module path so
// that the crate root's `RegistryError` stays the declarative package registry's.
pub use capability_registry::{CapabilityRegistry, Provider};
pub use host::{
    default_plugin_directory, ExternalPluginHost, HostError, HostedPlugin, HostedTool,
    PluginTransport, StdioTransport, HOST_PROTOCOL_VERSION,
};
pub use manifest::{
    check_pin, discover, hash_directory, load_manifest,
    validate_manifest as validate_external_manifest, CatalogEntry, ExternalPluginManifest,
    ExternalTool, ManifestError, KNOWN_PERMISSIONS, MANIFEST_FILE,
    SUPPORTED_API_VERSION as EXTERNAL_API_VERSION,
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Stable reverse-domain or namespaced ID, for example `phoenix.tools.filesystem`.
    pub id: String,
    pub version: String,
    pub api_version: u32,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub requested_permissions: BTreeSet<String>,
}

impl PluginManifest {
    pub fn new(id: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            api_version: PLUGIN_API_VERSION,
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
    pub capabilities: Vec<String>,
    pub granted_permissions: Vec<String>,
    pub state: PluginState,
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

    /// Register services and hooks only. Heavy work belongs behind bounded, lazy operations.
    async fn activate(&self, context: PluginContext) -> Result<(), String>;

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
                capabilities: manifest.capabilities.clone(),
                granted_permissions: config
                    .get(id)
                    .map(|cfg| cfg.grants.iter().cloned().collect())
                    .unwrap_or_default(),
                state: if enabled.contains(id) {
                    PluginState::Stopped
                } else {
                    PluginState::Disabled
                },
            })
            .collect();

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
                let _ = plugin.deactivate().await;
                self.statuses.iter_mut().find(|s| s.id == id).unwrap().state = PluginState::Failed;
                self.rollback().await;
                return Err(PluginError::Activation {
                    plugin: id,
                    message,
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
            if let Err(message) = active.plugin.deactivate().await {
                let error = PluginError::Shutdown {
                    plugin: active.manifest.id.clone(),
                    message,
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
            let _ = active.plugin.deactivate().await;
            if let Some(status) = self
                .statuses
                .iter_mut()
                .find(|s| s.id == active.manifest.id)
            {
                status.state = PluginState::Stopped;
            }
        }
    }
}

fn validate_manifest(manifest: &PluginManifest) -> Result<(), PluginError> {
    let id_ok = !manifest.id.is_empty()
        && manifest.id.len() <= 128
        && manifest.id.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || byte == b'-'
                        || byte == b'_'
                })
        });
    if !id_ok {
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
    let unique = manifest.dependencies.iter().collect::<BTreeSet<_>>();
    if unique.len() != manifest.dependencies.len() || unique.contains(&&manifest.id) {
        return Err(PluginError::InvalidManifest(format!(
            "invalid dependencies for `{}`",
            manifest.id
        )));
    }
    Ok(())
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
