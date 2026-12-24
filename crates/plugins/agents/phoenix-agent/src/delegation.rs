use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};

use async_trait::async_trait;
use phoenix_config::DelegationConfig;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde_json::{json, Value};

pub const DEFAULT_BACKEND: &str = "default";

pub const RESERVED_TASK_PARAMETERS: &[&str] = &[
    "task",
    "tasks",
    "agent",
    "mode",
    "context",
    "output_schema",
    "group",
    "goal",
    "index",
    "images",
    "role",
    "toolsets",
    "acp_command",
    "acp_args",
    "provider",
    "model",
    "base_url",
    "api_key",
    "api_mode",
];

pub const ROUTE_KEYS: &[&str] = &[
    "model",
    "provider",
    "base_url",
    "api_key",
    "api_mode",
    "request_overrides",
    "reasoning_effort",
    "service_tier",
    "fallback_providers",
    "label",
];

pub const VALID_REASONING_EFFORTS: &[&str] =
    &["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceTier {
    Priority,
    UltraFast,
}

impl ServiceTier {
    pub fn parse(word: &str) -> Result<Option<ServiceTier>, String> {
        let word = word.trim();
        match word.to_ascii_lowercase().as_str() {
            "" | "normal" | "default" | "standard" | "off" | "none" => Ok(None),
            "fast" | "priority" | "on" => Ok(Some(ServiceTier::Priority)),
            "ultrafast" | "ultra" => Ok(Some(ServiceTier::UltraFast)),
            other => Err(format!(
                "Unknown service_tier '{other}'. Use normal, fast, or ultrafast."
            )),
        }
    }

    pub fn word(tier: Option<ServiceTier>) -> &'static str {
        match tier {
            Some(ServiceTier::Priority) => "fast",
            Some(ServiceTier::UltraFast) => "ultrafast",
            None => "normal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasoningEffort {
    Disabled,
    Minimal,
    Low,
    Medium,
    High,
    XHigh,
    Max,
    Ultra,
}

impl ReasoningEffort {
    pub fn parse(value: &str) -> Option<ReasoningEffort> {
        match value.trim().to_ascii_lowercase().as_str() {
            "none" | "false" | "disabled" => Some(ReasoningEffort::Disabled),
            "minimal" => Some(ReasoningEffort::Minimal),
            "low" => Some(ReasoningEffort::Low),
            "medium" => Some(ReasoningEffort::Medium),
            "high" => Some(ReasoningEffort::High),
            "xhigh" => Some(ReasoningEffort::XHigh),
            "max" => Some(ReasoningEffort::Max),
            "ultra" => Some(ReasoningEffort::Ultra),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ReasoningEffort::Disabled => "none",
            ReasoningEffort::Minimal => "minimal",
            ReasoningEffort::Low => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High => "high",
            ReasoningEffort::XHigh => "xhigh",
            ReasoningEffort::Max => "max",
            ReasoningEffort::Ultra => "ultra",
        }
    }
}

#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct DelegationRouteError(pub String);

impl DelegationRouteError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DelegationRoute {
    pub model: Option<String>,
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub request_overrides: Option<BTreeMap<String, Value>>,
    pub reasoning_effort: Option<String>,
    pub service_tier: Option<ServiceTier>,
    pub fallback_providers: Option<Vec<String>>,
    pub label: Option<String>,
    pub backend: String,
}

impl DelegationRoute {
    pub fn report(&self) -> Option<Value> {
        if self.backend == DEFAULT_BACKEND && self.label.is_none() {
            return None;
        }
        let mut report = json!({ "backend": self.backend });
        if let Some(label) = &self.label {
            report["label"] = json!(label);
        }
        if let Some(provider) = &self.provider {
            report["provider"] = json!(provider);
        }
        if let Some(model) = &self.model {
            report["model"] = json!(model);
        }
        report["reasoning_effort"] = json!(self
            .reasoning_effort
            .as_deref()
            .and_then(ReasoningEffort::parse)
            .map(|effort| effort.as_str())
            .unwrap_or("none"));
        report["service_tier"] = json!(ServiceTier::word(self.service_tier));
        Some(report)
    }

    pub fn refused_report(&self) -> Value {
        let mut report = self.report().unwrap_or(json!({ "backend": self.backend }));
        report["refused"] = json!(true);
        report
    }
}

#[derive(Debug, Clone)]
pub struct DelegationTaskInput {
    pub goal: String,
    pub context: String,
    pub index: usize,
    pub parameters: BTreeMap<String, Value>,
}

pub trait DelegationProvider: Send + Sync {
    fn name(&self) -> &str;

    fn display_name(&self) -> &str {
        self.name()
    }

    fn summary(&self) -> String {
        String::new()
    }

    fn is_available(&self) -> bool {
        true
    }

    fn unavailable_reason(&self) -> String {
        String::new()
    }

    fn task_parameters(
        &self,
        _settings: Option<&toml_deps::Settings>,
    ) -> Result<BTreeMap<String, Value>, DelegationRouteError> {
        Ok(BTreeMap::new())
    }

    fn description(&self, _settings: Option<&toml_deps::Settings>) -> String {
        String::new()
    }

    fn route_task(
        &self,
        task: &DelegationTaskInput,
        config: &DelegationConfig,
    ) -> Result<DelegationRoute, DelegationRouteError>;
}

pub struct DefaultDelegationProvider;

impl DelegationProvider for DefaultDelegationProvider {
    fn name(&self) -> &str {
        DEFAULT_BACKEND
    }

    fn display_name(&self) -> &str {
        "Default"
    }

    fn summary(&self) -> String {
        "Every subagent uses delegation.model / delegation.provider, else the parent's model."
            .into()
    }

    fn route_task(
        &self,
        _task: &DelegationTaskInput,
        config: &DelegationConfig,
    ) -> Result<DelegationRoute, DelegationRouteError> {
        Ok(DelegationRoute {
            model: config.model.clone().filter(|m| !m.trim().is_empty()),
            provider: config.provider.clone().filter(|p| !p.trim().is_empty()),
            reasoning_effort: (!config.reasoning_effort.trim().is_empty())
                .then(|| config.reasoning_effort.trim().to_string()),
            fallback_providers: config.fallback_providers.clone(),
            backend: DEFAULT_BACKEND.into(),
            ..Default::default()
        })
    }
}

pub struct DelegationProviderPlugin {
    provider: Arc<dyn DelegationProvider>,
    normalized_name: String,
    manifest: PluginManifest,
    registry: Arc<DelegationRegistry>,
    requires_composed_registry: bool,
}

impl DelegationProviderPlugin {
    pub fn new(provider: Arc<dyn DelegationProvider>) -> Result<Self, String> {
        Self::build(provider, global_registry_handle(), false)
    }

    pub fn with_registry(
        provider: Arc<dyn DelegationProvider>,
        registry: Arc<DelegationRegistry>,
    ) -> Result<Self, String> {
        Self::build(provider, registry, true)
    }

    fn build(
        provider: Arc<dyn DelegationProvider>,
        registry: Arc<DelegationRegistry>,
        declare_host_dependency: bool,
    ) -> Result<Self, String> {
        let normalized_name = provider.name().trim().to_ascii_lowercase();
        if normalized_name.is_empty()
            || normalized_name.len() > 64
            || !normalized_name.bytes().enumerate().all(|(index, byte)| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || (index > 0 && matches!(byte, b'_' | b'-'))
            })
            || !normalized_name.as_bytes()[0].is_ascii_lowercase()
        {
            return Err(format!(
                "delegation provider name `{}` must start with a lowercase letter and contain only lowercase letters, digits, `_` or `-`",
                provider.name()
            ));
        }
        if normalized_name == DEFAULT_BACKEND {
            return Err("the built-in default delegation provider is host-owned".into());
        }
        let slug = normalized_name.replace('-', "_");
        let mut manifest = PluginManifest::new(
            format!("phoenix.subagents.providers.{slug}"),
            env!("CARGO_PKG_VERSION"),
        );
        manifest.category = Some(phoenix_plugins::PluginCategory::new(
            "subagents",
            "delegation_provider",
        ));
        if declare_host_dependency {
            manifest
                .dependencies
                .push("phoenix.subagents.provider_registry".into());
        }
        manifest
            .capabilities
            .push(format!("subagent.route.{normalized_name}"));
        Ok(Self {
            provider,
            normalized_name,
            manifest,
            registry,
            requires_composed_registry: declare_host_dependency,
        })
    }

    pub fn provider(&self) -> &Arc<dyn DelegationProvider> {
        &self.provider
    }
}

#[async_trait]
impl PhoenixPlugin for DelegationProviderPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        if self.requires_composed_registry {
            let hosted = context
                .service::<DelegationRegistry>("phoenix.subagents.provider_registry")
                .map_err(|error| error.to_string())?;
            if !Arc::ptr_eq(&hosted, &self.registry) {
                return Err(
                    "the provider was constructed with a different registry than its host service"
                        .into(),
                );
            }
        }
        self.registry
            .register_plugin(self.normalized_name.clone(), self.provider.clone())
    }

    async fn deactivate(&self) -> Result<(), String> {
        self.registry
            .unregister_plugin(&self.normalized_name, &self.provider);
        Ok(())
    }
}

pub mod toml_deps {
    pub type Settings = toml::Value;
}

#[derive(Default)]
pub struct DelegationRegistry {
    providers: RwLock<HashMap<String, Arc<dyn DelegationProvider>>>,
}

impl DelegationRegistry {
    pub const PLUGIN_ID: &'static str = "phoenix.subagents.provider_registry";
    pub const SERVICE: &'static str = "phoenix.subagents.provider_registry";

    pub fn new() -> Self {
        let registry = Self::default();
        registry.register(Arc::new(DefaultDelegationProvider));
        registry
    }

    pub fn register(&self, provider: Arc<dyn DelegationProvider>) {
        let key = provider.name().trim().to_lowercase();
        // The guarded value is a plain map of provider handles; every mutation
        // is one insert/remove, so a panic elsewhere cannot leave it half
        // written. Recovering the guard keeps delegation available instead of
        // panicking every later request on a poisoned lock.
        self.providers
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, provider);
    }

    pub fn register_plugin(
        &self,
        name: String,
        provider: Arc<dyn DelegationProvider>,
    ) -> Result<(), String> {
        let key = name.trim().to_ascii_lowercase();
        if key.is_empty() || provider.name().trim().to_ascii_lowercase() != key {
            return Err("delegation plugin name must match its provider's stable name".into());
        }
        if key == DEFAULT_BACKEND {
            return Err("delegation plugins cannot replace the built-in default provider".into());
        }
        let mut providers = self
            .providers
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if providers.contains_key(&key) {
            return Err(format!("delegation provider `{key}` is already registered"));
        }
        providers.insert(key, provider);
        Ok(())
    }

    pub fn unregister_plugin(&self, name: &str, expected: &Arc<dyn DelegationProvider>) -> bool {
        let key = name.trim().to_ascii_lowercase();
        let mut providers = self
            .providers
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let is_owner = providers
            .get(&key)
            .is_some_and(|current| Arc::ptr_eq(current, expected));
        if is_owner {
            providers.remove(&key);
        }
        is_owner
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn DelegationProvider>> {
        let key = name.trim().to_lowercase();
        self.providers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&key)
            .cloned()
    }

    pub fn list_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .providers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    }

    pub fn backend_info(&self, name: &str) -> BackendInfo {
        let key = name.trim().to_lowercase();
        let (label, description, available, reason) = match self.get(&key) {
            Some(provider) => {
                let available = provider.is_available();
                let reason = if available {
                    String::new()
                } else {
                    let fix = provider.unavailable_reason();
                    if fix.is_empty() {
                        format!(
                            "Delegation backend '{key}' is unavailable here. Fix its setup, or \
                             switch back to the default backend: `/delegation default` for this \
                             session, or `phoenix config set delegation.backend default`."
                        )
                    } else {
                        fix
                    }
                };
                (
                    provider.display_name().to_string(),
                    provider.summary(),
                    available,
                    reason,
                )
            }
            None => {
                let reason = if key == DEFAULT_BACKEND {
                    "No default delegation strategy is available: the bundled `default` backend \
                     is disabled."
                        .to_string()
                } else {
                    format!(
                        "Delegation backend '{key}' is not installed: no enabled backend provides \
                         it. Switch back to the default backend (`phoenix config set \
                         delegation.backend default`)."
                    )
                };
                (key.clone(), String::new(), false, reason)
            }
        };
        BackendInfo {
            name: key,
            label,
            description,
            available,
            reason,
        }
    }

    pub fn active_provider(
        &self,
        config: &DelegationConfig,
    ) -> Result<Arc<dyn DelegationProvider>, DelegationRouteError> {
        let name = config.configured_backend();
        let info = self.backend_info(name);
        if !info.available {
            return Err(DelegationRouteError(format!(
                "{} No subagent was started.",
                info.reason
            )));
        }
        self.get(name).ok_or_else(|| {
            DelegationRouteError(format!("{} No subagent was started.", info.reason))
        })
    }
}

pub struct DelegationRegistryPlugin {
    manifest: PluginManifest,
    registry: Arc<DelegationRegistry>,
}

impl DelegationRegistryPlugin {
    pub fn new(registry: Arc<DelegationRegistry>) -> Self {
        let mut manifest =
            PluginManifest::new(DelegationRegistry::PLUGIN_ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("subagents", "provider_registry"));
        manifest
            .capabilities
            .push("subagents.provider_registry".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, registry }
    }
}

#[async_trait]
impl PhoenixPlugin for DelegationRegistryPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(DelegationRegistry::SERVICE, self.registry.clone())
            .map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BackendInfo {
    pub name: String,
    pub label: String,
    pub description: String,
    pub available: bool,
    pub reason: String,
}

impl BackendInfo {
    pub fn to_value(&self) -> Value {
        json!({
            "name": self.name,
            "label": self.label,
            "description": self.description,
            "available": self.available,
            "reason": self.reason,
        })
    }
}

pub fn global_registry() -> &'static DelegationRegistry {
    global_registry_cell().as_ref()
}

pub fn global_registry_handle() -> Arc<DelegationRegistry> {
    global_registry_cell().clone()
}

fn global_registry_cell() -> &'static Arc<DelegationRegistry> {
    static REGISTRY: OnceLock<Arc<DelegationRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Arc::new(DelegationRegistry::new()))
}

#[derive(Debug, Clone)]
pub struct TaskRoute {
    pub route: DelegationRoute,
    pub error: Option<String>,
}

impl TaskRoute {
    pub fn refused(&self) -> bool {
        self.error.is_some()
    }
}

fn backend_settings<'a>(config: &'a DelegationConfig, name: &str) -> Option<&'a toml::Value> {
    config.backends.get(name)
}

fn declared_parameters(
    provider: &dyn DelegationProvider,
    config: &DelegationConfig,
) -> Result<BTreeMap<String, Value>, DelegationRouteError> {
    let settings = backend_settings(config, provider.name());
    let declared = provider.task_parameters(settings)?;
    let mut cleaned = BTreeMap::new();
    for (name, schema) in declared {
        if RESERVED_TASK_PARAMETERS.contains(&name.as_str()) {
            return Err(DelegationRouteError::new(format!(
                "delegation backend '{}' declared the reserved task parameter '{name}'",
                provider.name()
            )));
        }
        let mut characters = name.chars();
        let valid = matches!(characters.next(), Some(first) if first.is_ascii_lowercase()) && {
            let rest = characters.as_str();
            !rest.is_empty()
                && rest.len() <= 64
                && rest
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        if !valid {
            return Err(DelegationRouteError::new(format!(
                "delegation backend '{}' declared a task parameter '{name}' that does not match \
                 ^[a-z][a-z0-9_]{{0,63}}$",
                provider.name()
            )));
        }
        if !schema.is_object() {
            return Err(DelegationRouteError::new(format!(
                "delegation backend '{}' declared a task parameter '{name}' whose schema is not \
                 an object",
                provider.name()
            )));
        }
        let allowed_keywords = [
            "type",
            "description",
            "enum",
            "minLength",
            "maxLength",
            "minimum",
            "maximum",
            "minItems",
            "maxItems",
        ];
        if let Some(keyword) = schema.as_object().and_then(|object| {
            object
                .keys()
                .find(|key| !allowed_keywords.contains(&key.as_str()))
        }) {
            return Err(DelegationRouteError::new(format!(
                "delegation backend '{}' declared unsupported schema keyword '{keyword}' for '{name}'",
                provider.name()
            )));
        }
        let Some(kind) = schema.get("type").and_then(Value::as_str) else {
            return Err(DelegationRouteError::new(format!(
                "delegation backend '{}' must declare a supported JSON type for task parameter '{name}'",
                provider.name()
            )));
        };
        if !matches!(
            kind,
            "string" | "integer" | "number" | "boolean" | "object" | "array" | "null"
        ) {
            return Err(DelegationRouteError::new(format!(
                "delegation backend '{}' declared an unsupported JSON type '{kind}' for '{name}'",
                provider.name()
            )));
        }
        if let Some(description) = schema.get("description") {
            if !description.is_string() {
                return Err(DelegationRouteError::new(format!(
                    "delegation backend '{}' declared a non-string description for task parameter '{name}'",
                    provider.name()
                )));
            }
        }
        for (keyword, integer_kind) in [
            ("minLength", "string"),
            ("maxLength", "string"),
            ("minimum", "number"),
            ("maximum", "number"),
            ("minItems", "array"),
            ("maxItems", "array"),
        ] {
            if let Some(constraint) = schema.get(keyword) {
                let valid_value = if integer_kind == "number" {
                    constraint.as_f64().is_some()
                } else {
                    constraint.as_u64().is_some()
                };
                if kind != integer_kind && !(integer_kind == "number" && kind == "integer") {
                    return Err(DelegationRouteError::new(format!(
                        "delegation backend '{}' used '{keyword}' on non-{integer_kind} task parameter '{name}'",
                        provider.name()
                    )));
                }
                if !valid_value {
                    return Err(DelegationRouteError::new(format!(
                        "delegation backend '{}' declared an invalid '{keyword}' bound for task parameter '{name}'",
                        provider.name()
                    )));
                }
            }
        }
        if let (Some(min), Some(max)) = (
            schema.get("minLength").and_then(Value::as_u64),
            schema.get("maxLength").and_then(Value::as_u64),
        ) {
            if min > max {
                return Err(DelegationRouteError::new(format!(
                    "delegation backend '{}' declared minLength greater than maxLength for '{name}'",
                    provider.name()
                )));
            }
        }
        if let (Some(min), Some(max)) = (
            schema.get("minimum").and_then(Value::as_f64),
            schema.get("maximum").and_then(Value::as_f64),
        ) {
            if min > max {
                return Err(DelegationRouteError::new(format!(
                    "delegation backend '{}' declared minimum greater than maximum for '{name}'",
                    provider.name()
                )));
            }
        }
        if let (Some(min), Some(max)) = (
            schema.get("minItems").and_then(Value::as_u64),
            schema.get("maxItems").and_then(Value::as_u64),
        ) {
            if min > max {
                return Err(DelegationRouteError::new(format!(
                    "delegation backend '{}' declared minItems greater than maxItems for '{name}'",
                    provider.name()
                )));
            }
        }
        if let Some(options) = schema.get("enum") {
            let Some(options) = options.as_array().filter(|options| !options.is_empty()) else {
                return Err(DelegationRouteError::new(format!(
                    "delegation backend '{}' declared an empty or invalid enum for task parameter '{name}'",
                    provider.name()
                )));
            };
            let mut value_schema = schema.clone();
            value_schema
                .as_object_mut()
                .expect("schema was checked as an object")
                .remove("enum");
            for option in options {
                if let Some(reason) = validate_provider_parameter(&name, option, &value_schema) {
                    return Err(DelegationRouteError::new(format!(
                        "delegation backend '{}' declared invalid enum values for '{name}': {reason}",
                        provider.name()
                    )));
                }
            }
        }
        cleaned.insert(name, schema);
    }
    Ok(cleaned)
}

fn clean_route(route: Value, backend: &str) -> Result<DelegationRoute, DelegationRouteError> {
    let Some(object) = route.as_object() else {
        return Err(DelegationRouteError::new(format!(
            "delegation backend '{backend}' returned no route."
        )));
    };
    let text = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|value| !value.trim().is_empty())
    };
    let mut cleaned = DelegationRoute {
        model: text("model"),
        provider: text("provider"),
        base_url: text("base_url"),
        api_key: text("api_key"),
        reasoning_effort: text("reasoning_effort"),
        label: text("label"),
        backend: backend.to_string(),
        ..Default::default()
    };
    if let Some(value) = object.get("request_overrides") {
        if let Some(map) = value.as_object() {
            cleaned.request_overrides = Some(
                map.iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            );
        }
    }
    if let Some(value) = object.get("fallback_providers") {
        if let Some(list) = value.as_array() {
            let providers = list
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>();
            cleaned.fallback_providers = Some(providers);
        }
    }
    if let Some(word) = object.get("service_tier").and_then(Value::as_str) {
        cleaned.service_tier = ServiceTier::parse(word).map_err(DelegationRouteError::new)?;
    }
    Ok(cleaned)
}

fn check_route_effort(route: &DelegationRoute, index: usize) -> Result<(), DelegationRouteError> {
    if let Some(effort) = route.effort_word() {
        if ReasoningEffort::parse(effort).is_none() {
            return Err(DelegationRouteError(format!(
                "Task {index}: unknown reasoning_effort '{effort}' on this route. Use none or one \
                 of: {}.",
                VALID_REASONING_EFFORTS.join(", ")
            )));
        }
    }
    Ok(())
}

impl DelegationRoute {
    fn effort_word(&self) -> Option<&str> {
        self.reasoning_effort.as_deref()
    }

    fn inherit_fallback(&mut self, config: &DelegationConfig) {
        if self.fallback_providers.is_none() {
            self.fallback_providers = config.fallback_providers.clone();
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DelegationCallArgs {
    pub parameters: Vec<BTreeMap<String, Value>>,
}

pub fn resolve_task_routes(
    tasks: &[DelegationTaskInput],
    config: &DelegationConfig,
    pinned_backend: Option<&str>,
) -> (Vec<TaskRoute>, Option<String>) {
    resolve_task_routes_with_registry(global_registry(), tasks, config, pinned_backend)
}

pub fn resolve_task_routes_with_registry(
    registry: &DelegationRegistry,
    tasks: &[DelegationTaskInput],
    config: &DelegationConfig,
    pinned_backend: Option<&str>,
) -> (Vec<TaskRoute>, Option<String>) {
    let mut effective = config.clone();
    if let Some(pinned) = pinned_backend
        .map(str::trim)
        .filter(|pinned| !pinned.is_empty())
    {
        effective.backend = pinned.to_string();
    }
    let provider = match registry.active_provider(&effective) {
        Ok(provider) => provider,
        Err(error) => return (Vec::new(), Some(error.0)),
    };
    let declared = match declared_parameters(provider.as_ref(), &effective) {
        Ok(declared) => declared,
        Err(error) => return (Vec::new(), Some(error.0)),
    };
    let backend = provider.name().trim().to_lowercase();
    let mut routes = Vec::with_capacity(tasks.len());
    for task in tasks {
        let route = route_one(provider.as_ref(), task, &effective, &declared, &backend);
        routes.push(route);
    }
    (routes, None)
}

fn route_one(
    provider: &dyn DelegationProvider,
    task: &DelegationTaskInput,
    config: &DelegationConfig,
    declared: &BTreeMap<String, Value>,
    backend: &str,
) -> TaskRoute {
    for (name, value) in &task.parameters {
        if value.is_null() && !declared.contains_key(name) {
            continue;
        }
        if !declared.contains_key(name) {
            return TaskRoute {
                route: DelegationRoute {
                    backend: backend.into(),
                    ..Default::default()
                },
                error: Some(format!(
                    "Task {}: this delegation backend does not declare the parameter '{name}'. \
                     Switch the session to a backend that does, or drop the parameter.",
                    task.index
                )),
            };
        }
        if let Some(schema) = declared.get(name) {
            if let Some(reason) = validate_provider_parameter(name, value, schema) {
                return TaskRoute {
                    route: DelegationRoute {
                        backend: backend.into(),
                        ..Default::default()
                    },
                    error: Some(format!("Task {}: {reason}", task.index)),
                };
            }
        }
    }
    let result = provider.route_task(task, config);
    match result {
        Ok(mut route) => {
            if let Err(error) = check_route_effort(&route, task.index) {
                return TaskRoute {
                    route: DelegationRoute {
                        backend: backend.into(),
                        ..Default::default()
                    },
                    error: Some(error.0),
                };
            }
            if route.base_url.is_some()
                || route.api_key.is_some()
                || route.service_tier.is_some()
                || route.fallback_providers.is_some()
                || route
                    .request_overrides
                    .as_ref()
                    .is_some_and(|overrides| !overrides.is_empty())
            {
                return TaskRoute {
                    route: DelegationRoute {
                        backend: backend.into(),
                        ..Default::default()
                    },
                    error: Some(format!(
                        "Task {}: the route carries endpoint credentials, request overrides, \
                         service tiers, or custom fallback providers that Phoenix does not apply; \
                         children use configured [[models]] entries and the host's fallback policy. \
                         Remove those unsupported fields from the backend's route.",
                        task.index
                    )),
                };
            }
            route.inherit_fallback(config);
            TaskRoute { route, error: None }
        }
        Err(error) => TaskRoute {
            route: DelegationRoute {
                backend: backend.into(),
                ..Default::default()
            },
            error: Some(format!("Task {}: {}", task.index, error.0)),
        },
    }
}

fn validate_provider_parameter(name: &str, value: &Value, schema: &Value) -> Option<String> {
    let kind = schema.get("type").and_then(Value::as_str);
    let type_matches = match kind {
        Some("string") => value.is_string(),
        Some("integer") => value.as_i64().is_some() || value.as_u64().is_some(),
        Some("number") => value.is_number(),
        Some("boolean") => value.is_boolean(),
        Some("object") => value.is_object(),
        Some("array") => value.is_array(),
        Some("null") => value.is_null(),
        _ => true,
    };
    if !type_matches {
        return Some(format!(
            "'{name}' must have JSON type `{}`",
            kind.unwrap_or("any")
        ));
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array) {
        if !options.contains(value) {
            let values = options
                .iter()
                .map(|option| {
                    option
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| option.to_string())
                })
                .collect::<Vec<_>>()
                .join(", ");
            return Some(format!("'{name}' must be one of {values}"));
        }
    }
    if let Some(text) = value.as_str() {
        let length = text.chars().count() as u64;
        if schema
            .get("minLength")
            .and_then(Value::as_u64)
            .is_some_and(|min| length < min)
        {
            return Some(format!("'{name}' is shorter than its declared minimum"));
        }
        if schema
            .get("maxLength")
            .and_then(Value::as_u64)
            .is_some_and(|max| length > max)
        {
            return Some(format!("'{name}' is longer than its declared maximum"));
        }
    }
    if let Some(number) = value.as_f64() {
        if schema
            .get("minimum")
            .and_then(Value::as_f64)
            .is_some_and(|min| number < min)
        {
            return Some(format!("'{name}' is below its declared minimum"));
        }
        if schema
            .get("maximum")
            .and_then(Value::as_f64)
            .is_some_and(|max| number > max)
        {
            return Some(format!("'{name}' is above its declared maximum"));
        }
    }
    if let Some(items) = value.as_array() {
        let length = items.len() as u64;
        if schema
            .get("minItems")
            .and_then(Value::as_u64)
            .is_some_and(|min| length < min)
        {
            return Some(format!(
                "'{name}' has fewer items than its declared minimum"
            ));
        }
        if schema
            .get("maxItems")
            .and_then(Value::as_u64)
            .is_some_and(|max| length > max)
        {
            return Some(format!("'{name}' has more items than its declared maximum"));
        }
    }
    None
}

pub fn schema_extension(config: &DelegationConfig) -> (BTreeMap<String, Value>, String) {
    schema_extension_with_registry(global_registry(), config)
}

pub fn schema_extension_with_registry(
    registry: &DelegationRegistry,
    config: &DelegationConfig,
) -> (BTreeMap<String, Value>, String) {
    match checked_schema_extension_with_registry(registry, config) {
        Ok(extension) => extension,
        Err(error) => {
            tracing::warn!(%error, "delegation backend schema extension failed");
            (BTreeMap::new(), String::new())
        }
    }
}

pub fn checked_schema_extension_with_registry(
    registry: &DelegationRegistry,
    config: &DelegationConfig,
) -> Result<(BTreeMap<String, Value>, String), DelegationRouteError> {
    match registry.active_provider(config) {
        Ok(provider) => {
            let parameters = declared_parameters(provider.as_ref(), config)?;
            let settings = backend_settings(config, provider.name());
            Ok((parameters, provider.description(settings)))
        }
        Err(error) => Err(error),
    }
}

pub struct DelegationSwitch {
    backend: RwLock<String>,
    session_pins: std::sync::Mutex<HashMap<String, String>>,
    rebuild_requests: std::sync::Mutex<HashSet<String>>,
    registry: Arc<DelegationRegistry>,
}

impl Default for DelegationSwitch {
    fn default() -> Self {
        Self::new(DEFAULT_BACKEND)
    }
}

impl DelegationSwitch {
    pub fn new(initial: impl Into<String>) -> Self {
        Self::with_registry(initial, global_registry_handle())
    }

    pub fn with_registry(initial: impl Into<String>, registry: Arc<DelegationRegistry>) -> Self {
        let initial: String = initial.into();
        Self {
            backend: RwLock::new(initial.trim().to_lowercase()),
            session_pins: std::sync::Mutex::new(HashMap::new()),
            rebuild_requests: std::sync::Mutex::new(HashSet::new()),
            registry,
        }
    }

    pub fn current(&self) -> String {
        self.backend
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .trim()
            .to_lowercase()
    }

    pub fn pinned_for(&self, session_key: &str) -> String {
        if self.take_rebuild(session_key) {
            self.session_pins
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(session_key);
        }
        let mut pins = self
            .session_pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pins.entry(session_key.to_string())
            .or_insert_with(|| self.current())
            .clone()
    }

    pub fn unpin(&self, session_key: &str) {
        self.session_pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(session_key);
    }

    pub fn set_backend(&self, name: &str) -> Result<(), String> {
        let key = name.trim().to_lowercase();
        let info = self.registry.backend_info(&key);
        if !info.available {
            return Err(info.reason);
        }
        *self
            .backend
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = key;
        Ok(())
    }

    /// Records a one-shot rebuild for `session_key`, answering whether it was
    /// recorded. A blank key can never match a session, so it is refused
    /// instead of being stored as an entry that silently never fires.
    pub fn request_rebuild(&self, session_key: &str) -> bool {
        let session_key = session_key.trim();
        if session_key.is_empty() {
            return false;
        }
        self.rebuild_requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(session_key.to_string());
        true
    }

    pub fn take_rebuild(&self, session_key: &str) -> bool {
        self.rebuild_requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(session_key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> DelegationConfig {
        DelegationConfig::default()
    }

    fn task(goal: &str) -> DelegationTaskInput {
        DelegationTaskInput {
            goal: goal.into(),
            context: String::new(),
            index: 0,
            parameters: BTreeMap::new(),
        }
    }

    #[test]
    fn service_tier_words_parse_exactly() {
        assert_eq!(
            ServiceTier::parse("fast").unwrap(),
            Some(ServiceTier::Priority)
        );
        assert_eq!(
            ServiceTier::parse("priority").unwrap(),
            Some(ServiceTier::Priority)
        );
        assert_eq!(
            ServiceTier::parse("on").unwrap(),
            Some(ServiceTier::Priority)
        );
        assert_eq!(
            ServiceTier::parse("ultrafast").unwrap(),
            Some(ServiceTier::UltraFast)
        );
        assert_eq!(ServiceTier::parse("").unwrap(), None);
        assert_eq!(ServiceTier::parse("normal").unwrap(), None);
        assert!(ServiceTier::parse("auto").is_err());
        assert_eq!(
            ServiceTier::parse("turbo").unwrap_err(),
            "Unknown service_tier 'turbo'. Use normal, fast, or ultrafast."
        );
        assert_eq!(ServiceTier::word(Some(ServiceTier::Priority)), "fast");
        assert_eq!(ServiceTier::word(None), "normal");
    }

    #[test]
    fn provider_parameter_values_are_checked_against_declared_types_and_bounds() {
        let schema = json!({
            "type": "string",
            "enum": ["shallow", "deep"],
            "minLength": 4,
            "maxLength": 8
        });
        assert!(validate_provider_parameter("depth", &json!("deep"), &schema).is_none());
        assert!(validate_provider_parameter("depth", &json!("wide"), &schema).is_some());
        assert!(validate_provider_parameter("depth", &json!(42), &schema).is_some());
    }

    struct SchemaBackend(BTreeMap<String, Value>);

    impl DelegationProvider for SchemaBackend {
        fn name(&self) -> &str {
            "schema_test"
        }

        fn task_parameters(
            &self,
            _settings: Option<&toml_deps::Settings>,
        ) -> Result<BTreeMap<String, Value>, DelegationRouteError> {
            Ok(self.0.clone())
        }

        fn route_task(
            &self,
            _task: &DelegationTaskInput,
            _config: &DelegationConfig,
        ) -> Result<DelegationRoute, DelegationRouteError> {
            Ok(DelegationRoute::default())
        }
    }

    #[test]
    fn provider_schema_rejects_constraints_the_runtime_does_not_validate() {
        let unsupported = SchemaBackend(BTreeMap::from([(
            "depth".into(),
            json!({"type":"string","pattern":"^(shallow|deep)$"}),
        )]));
        let error = declared_parameters(&unsupported, &config()).unwrap_err();
        assert!(error
            .to_string()
            .contains("unsupported schema keyword 'pattern'"));

        let malformed_enum = SchemaBackend(BTreeMap::from([(
            "depth".into(),
            json!({"type":"string","enum":["deep",42]}),
        )]));
        let error = declared_parameters(&malformed_enum, &config()).unwrap_err();
        assert!(error.to_string().contains("invalid enum values"));
    }

    #[test]
    fn the_default_backend_routes_on_the_configured_model() {
        let mut config = config();
        config.model = Some("gpt-4o-mini".into());
        config.provider = Some("openai-compatible".into());
        let (routes, error) = resolve_task_routes(&[task("summarise the diff")], &config, None);
        assert!(error.is_none());
        assert_eq!(routes.len(), 1);
        assert_eq!(routes[0].route.model.as_deref(), Some("gpt-4o-mini"));
        assert_eq!(
            routes[0].route.provider.as_deref(),
            Some("openai-compatible")
        );
        assert!(routes[0].route.report().is_none());
    }

    #[test]
    fn an_unknown_backend_fails_closed() {
        let mut config = config();
        config.backend = "missing-backend".into();
        let (routes, error) = resolve_task_routes(&[task("anything")], &config, None);
        assert!(routes.is_empty());
        let error = error.expect("the whole call fails");
        assert!(
            error.contains("Delegation backend 'missing-backend' is not installed"),
            "{error}"
        );
        assert!(error.contains("No subagent was started."), "{error}");
    }

    #[test]
    fn a_pinned_backend_wins_over_the_configured_one() {
        let mut config = config();
        config.backend = "missing-backend".into();
        let (routes, error) = resolve_task_routes(&[task("x")], &config, Some(DEFAULT_BACKEND));
        assert!(error.is_none());
        assert_eq!(routes[0].route.backend, DEFAULT_BACKEND);
    }

    struct RefusingBackend;

    struct PluginLifecycleBackend;

    impl DelegationProvider for PluginLifecycleBackend {
        fn name(&self) -> &str {
            "plugin_lifecycle_test"
        }

        fn route_task(
            &self,
            _task: &DelegationTaskInput,
            _config: &DelegationConfig,
        ) -> Result<DelegationRoute, DelegationRouteError> {
            Ok(DelegationRoute {
                backend: "plugin_lifecycle_test".into(),
                ..Default::default()
            })
        }
    }

    #[tokio::test]
    async fn delegation_provider_plugin_joins_and_leaves_the_live_registry() {
        let registry = Arc::new(DelegationRegistry::new());
        let provider: Arc<dyn DelegationProvider> = Arc::new(PluginLifecycleBackend);
        let adapter = DelegationProviderPlugin::with_registry(provider, registry.clone()).unwrap();
        let plugin_id = adapter.manifest().id;
        let mut set = phoenix_plugins::PluginSet::new();
        let registry_plugin = phoenix_plugins::SharedServicePlugin::new(
            "phoenix.subagents.provider_registry",
            "1.0.0",
            "subagents",
            "provider_registry",
            "phoenix.subagents.provider_registry",
            registry.clone(),
        )
        .unwrap();
        set.register(Arc::new(registry_plugin)).unwrap();
        set.register(Arc::new(adapter)).unwrap();
        let mut registry_activation = phoenix_plugins::PluginActivation::default();
        registry_activation
            .grants
            .insert("services.register".into());
        set.configure("phoenix.subagents.provider_registry", registry_activation)
            .unwrap();
        let mut provider_activation = phoenix_plugins::PluginActivation::default();
        provider_activation
            .accessible_services
            .insert("phoenix.subagents.provider_registry".into());
        set.configure(&plugin_id, provider_activation).unwrap();

        let mut host = phoenix_plugins::PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert!(registry.get("plugin_lifecycle_test").is_some());
        assert_eq!(host.statuses().len(), 2);
        host.shutdown().await.unwrap();
        assert!(registry.get("plugin_lifecycle_test").is_none());
        assert!(registry.get(DEFAULT_BACKEND).is_some());
    }

    #[test]
    fn explicit_registry_routes_and_backend_switches_are_isolated_from_global_registry() {
        let registry = Arc::new(DelegationRegistry::new());
        let provider: Arc<dyn DelegationProvider> = Arc::new(PluginLifecycleBackend);
        registry
            .register_plugin("plugin_lifecycle_test".into(), provider)
            .unwrap();

        let mut config = config();
        config.backend = "plugin_lifecycle_test".into();
        let (routes, error) =
            resolve_task_routes_with_registry(&registry, &[task("route this")], &config, None);
        assert!(error.is_none());
        assert_eq!(routes[0].route.backend, "plugin_lifecycle_test");

        let switch = DelegationSwitch::with_registry(DEFAULT_BACKEND, registry);
        switch.set_backend("plugin_lifecycle_test").unwrap();
        assert_eq!(switch.current(), "plugin_lifecycle_test");
    }

    impl DelegationProvider for RefusingBackend {
        fn name(&self) -> &str {
            "refusing"
        }
        fn is_available(&self) -> bool {
            true
        }
        fn task_parameters(
            &self,
            _settings: Option<&toml_deps::Settings>,
        ) -> Result<BTreeMap<String, Value>, DelegationRouteError> {
            Ok(BTreeMap::from([(
                "depth".into(),
                json!({"type": "string", "enum": ["shallow", "deep"]}),
            )]))
        }
        fn route_task(
            &self,
            task: &DelegationTaskInput,
            _config: &DelegationConfig,
        ) -> Result<DelegationRoute, DelegationRouteError> {
            if task.parameters.get("depth").and_then(Value::as_str) == Some("deep") {
                Ok(DelegationRoute {
                    label: Some("deep run".into()),
                    backend: "refusing".into(),
                    ..Default::default()
                })
            } else {
                Err(DelegationRouteError(
                    "this backend only does deep runs".into(),
                ))
            }
        }
    }

    #[test]
    fn a_refused_task_fails_alone_and_the_enum_is_enforced() {
        global_registry().register(Arc::new(RefusingBackend));
        let mut config = config();
        config.backend = "refusing".into();

        let mut shallow = task("look");
        shallow.parameters.insert("depth".into(), json!("shallow"));
        let mut deep = task("look");
        deep.parameters.insert("depth".into(), json!("deep"));
        deep.index = 1;
        let (routes, error) = resolve_task_routes(&[shallow, deep], &config, None);
        assert!(error.is_none());
        assert_eq!(routes.len(), 2);
        assert!(routes[0].refused(), "the shallow task is refused alone");
        assert!(!routes[1].refused());
        assert_eq!(routes[1].route.label.as_deref(), Some("deep run"));
        let report = routes[1].route.report().expect("labelled routes report");
        assert_eq!(report["backend"], json!("refusing"));
        assert_eq!(report["label"], json!("deep run"));

        let mut bad = task("look");
        bad.parameters.insert("depth".into(), json!("medium"));
        let (routes, error) = resolve_task_routes(&[bad], &config, None);
        assert!(error.is_none());
        assert!(routes[0].refused());
        assert!(
            routes[0]
                .error
                .as_deref()
                .unwrap()
                .contains("'depth' must be one of shallow, deep"),
            "{:?}",
            routes[0].error
        );

        let mut undeclared = task("look");
        undeclared.parameters.insert("unknown_key".into(), json!(1));
        let (routes, error) = resolve_task_routes(&[undeclared], &config, None);
        assert!(error.is_none());
        assert!(routes[0].refused());
        assert!(routes[0]
            .error
            .as_deref()
            .unwrap()
            .contains("does not declare the parameter 'unknown_key'"));
    }

    #[test]
    fn route_keys_outside_the_vocabulary_are_dropped() {
        struct NoisyBackend;
        impl DelegationProvider for NoisyBackend {
            fn name(&self) -> &str {
                "noisy"
            }
            fn route_task(
                &self,
                _task: &DelegationTaskInput,
                _config: &DelegationConfig,
            ) -> Result<DelegationRoute, DelegationRouteError> {
                Ok(DelegationRoute {
                    label: Some("kept".into()),
                    backend: "noisy".into(),
                    ..Default::default()
                })
            }
        }
        impl NoisyBackend {
            fn noisy_route() -> Value {
                json!({
                    "label": "kept",
                    "model": "gpt-4o-mini",
                    "service_tier": "fast",
                    "reasoning_effort": "high",
                    "fallback_providers": ["anthropic"],
                    "sneaky_key": "dropped",
                })
            }
        }
        let cleaned =
            clean_route(NoisyBackend::noisy_route(), "noisy").expect("the route is an object");
        assert_eq!(cleaned.model.as_deref(), Some("gpt-4o-mini"));
        assert_eq!(cleaned.service_tier, Some(ServiceTier::Priority));
        assert_eq!(cleaned.reasoning_effort.as_deref(), Some("high"));
        assert_eq!(
            cleaned.fallback_providers.as_deref(),
            Some(["anthropic".to_string()].as_slice())
        );
        assert!(clean_route(json!("nope"), "noisy").is_err());
    }

    #[test]
    fn an_unknown_effort_on_a_route_refuses_the_task() {
        struct BadEffort;
        impl DelegationProvider for BadEffort {
            fn name(&self) -> &str {
                "bad-effort"
            }
            fn route_task(
                &self,
                _task: &DelegationTaskInput,
                _config: &DelegationConfig,
            ) -> Result<DelegationRoute, DelegationRouteError> {
                Ok(DelegationRoute {
                    reasoning_effort: Some("ludicrous".into()),
                    backend: "bad-effort".into(),
                    ..Default::default()
                })
            }
        }
        global_registry().register(Arc::new(BadEffort));
        let mut config = config();
        config.backend = "bad-effort".into();
        let (routes, error) = resolve_task_routes(&[task("x")], &config, None);
        assert!(error.is_none());
        assert!(routes[0].refused());
        assert!(routes[0]
            .error
            .as_deref()
            .unwrap()
            .contains("unknown reasoning_effort 'ludicrous'"));
    }

    #[test]
    fn a_route_without_its_own_fallback_inherits_the_configured_one() {
        struct Bare;
        impl DelegationProvider for Bare {
            fn name(&self) -> &str {
                "bare"
            }
            fn route_task(
                &self,
                _task: &DelegationTaskInput,
                _config: &DelegationConfig,
            ) -> Result<DelegationRoute, DelegationRouteError> {
                Ok(DelegationRoute {
                    backend: "bare".into(),
                    ..Default::default()
                })
            }
        }
        global_registry().register(Arc::new(Bare));
        let mut config = config();
        config.backend = "bare".into();
        config.fallback_providers = Some(vec!["anthropic".into(), "openai-compatible".into()]);
        let (routes, error) = resolve_task_routes(&[task("x")], &config, None);
        assert!(error.is_none());
        assert_eq!(
            routes[0].route.fallback_providers.as_deref(),
            Some(["anthropic".to_string(), "openai-compatible".to_string()].as_slice())
        );
    }

    #[test]
    fn the_switch_refuses_a_broken_backend_and_honours_one_shot_rebuilds() {
        let switch = DelegationSwitch::new(DEFAULT_BACKEND);
        assert_eq!(switch.current(), DEFAULT_BACKEND);
        let refused = switch
            .set_backend("definitely-missing")
            .expect_err("an unknown backend is refused");
        assert!(refused.contains("not installed"), "{refused}");
        assert_eq!(switch.current(), DEFAULT_BACKEND, "nothing was written");

        switch.request_rebuild("session-a");
        assert!(switch.take_rebuild("session-a"));
        assert!(
            !switch.take_rebuild("session-a"),
            "the rebuild request is one-shot"
        );
    }

    #[test]
    fn a_blank_rebuild_request_is_refused_instead_of_stored() {
        let switch = DelegationSwitch::new(DEFAULT_BACKEND);
        assert!(!switch.request_rebuild(""));
        assert!(!switch.request_rebuild("   "));
        assert!(
            !switch.take_rebuild(""),
            "nothing was recorded for a blank key"
        );
        assert!(
            !switch.take_rebuild("   "),
            "nothing was recorded for a whitespace key"
        );
        assert!(switch.request_rebuild(" session-a "));
        assert!(
            switch.take_rebuild("session-a"),
            "the key is stored trimmed, so the session that asks for it matches"
        );
    }

    #[test]
    fn a_session_pin_survives_a_global_switch_until_it_asks_for_a_rebuild() {
        global_registry().register(Arc::new(RefusingBackend));
        let switch = DelegationSwitch::new(DEFAULT_BACKEND);
        assert_eq!(switch.pinned_for("session-a"), DEFAULT_BACKEND);

        switch
            .set_backend("refusing")
            .expect("the refusing backend is registered and usable");
        assert_eq!(
            switch.pinned_for("session-a"),
            DEFAULT_BACKEND,
            "a pinned session keeps the backend it was built from"
        );
        assert_eq!(
            switch.pinned_for("session-b"),
            "refusing",
            "a new session pins the new backend"
        );

        switch.request_rebuild("session-a");
        assert_eq!(switch.pinned_for("session-a"), "refusing");
    }

    #[test]
    fn a_poisoned_delegation_lock_is_recovered_instead_of_panicking() {
        let switch = Arc::new(DelegationSwitch::new(DEFAULT_BACKEND));
        let poison_pins = switch.clone();
        let pins_crashed = std::thread::spawn(move || {
            let _guard = poison_pins.session_pins.lock().expect("lock the pins");
            panic!("poison the pin lock");
        })
        .join();
        assert!(pins_crashed.is_err(), "the helper thread poisons the lock");

        let poison_backend = switch.clone();
        let backend_crashed = std::thread::spawn(move || {
            let _guard = poison_backend.backend.write().expect("lock the backend");
            panic!("poison the backend lock");
        })
        .join();
        assert!(
            backend_crashed.is_err(),
            "the helper thread poisons the backend lock"
        );

        // Before the fix each of these panicked on the poisoned lock.
        assert_eq!(switch.current(), DEFAULT_BACKEND);
        assert_eq!(switch.pinned_for("session-a"), DEFAULT_BACKEND);
        switch.unpin("session-a");
        switch.request_rebuild("session-a");
        assert!(switch.take_rebuild("session-a"));
    }
}
