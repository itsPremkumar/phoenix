//! Delegation v3: pluggable backends, per-task routes, and speed tiers.
//!
//! Ported from Hermes Agent's delegation subsystem (`agent/delegation_registry.py`,
//! `agent/delegation_provider.py`, `agent/delegation_backends.py`,
//! `tools/delegate_tool_routes.py`, `tools/delegate_tool_tuning.py`; MIT, © 2026
//! Nous Research). A *backend* is a registered [`DelegationProvider`] keyed by a
//! lowercase name plus an optional free-form settings block at
//! `delegation.backends.<name>`; the provider turns each task into a *route* —
//! the model, provider, reasoning effort and service tier the child runs on.
//!
//! The invariants that make the subsystem correct, each enforced here:
//!
//! 1. **Fail closed.** An unknown or unavailable backend is a tool error naming it,
//!    never a quiet run on another route ([`DelegationRegistry::active_provider`]).
//! 2. **Per-task refusal.** A task the backend refuses fails alone; its siblings
//!    still run. The whole call is a tool error only when no task can run.
//! 3. **Reserved vocabulary.** Route keys outside [`ROUTE_KEYS`] and task parameters
//!    inside [`RESERVED_TASK_PARAMETERS`] are refused at build time, so a provider
//!    can never overwrite the core task fields.
//! 4. **Schema determinism.** The provider's task parameters and description are
//!    read only when the `delegate_task` schema is assembled, and must be
//!    deterministic for a given configuration: the schema is part of the prompt
//!    prefix, and a mid-conversation change would break the prompt cache.
//! 5. **Session pinning.** A session routes on the backend its `delegate_task`
//!    schema was built from. Switching the global backend applies to new sessions
//!    (or to the current one only when it asks for a rebuild), never mid-flight.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};

use phoenix_config::DelegationConfig;
use serde_json::{json, Value};

/// The name of the bundled default backend.
pub const DEFAULT_BACKEND: &str = "default";

/// Task keys owned by core: a backend's declared parameters may never take them.
pub const RESERVED_TASK_PARAMETERS: &[&str] = &[
    "goal",
    "context",
    "index",
    "output_schema",
    "images",
    "group",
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

/// Route keys core understands; anything else a provider returns is dropped.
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

/// The reasoning efforts a route may name.
pub const VALID_REASONING_EFFORTS: &[&str] =
    &["minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

/// The per-request service tiers. Displayed as `fast` and `ultrafast`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceTier {
    Priority,
    UltraFast,
}

impl ServiceTier {
    /// Parse one of the static tier words a route may carry. `priority` is the wire
    /// name; users may write `fast`, `priority` or `on`. Blank and the "normal"
    /// words mean no tier.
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

    /// The word a report shows: `priority` reads as `fast`, no tier as `normal`.
    pub fn word(tier: Option<ServiceTier>) -> &'static str {
        match tier {
            Some(ServiceTier::Priority) => "fast",
            Some(ServiceTier::UltraFast) => "ultrafast",
            None => "normal",
        }
    }
}

/// A parsed reasoning effort. `none` (also `false`/`disabled`) turns reasoning off.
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

/// A refusal raised while routing one task; the message becomes the tool error the
/// model reads for that task alone.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct DelegationRouteError(pub String);

impl DelegationRouteError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// The route one task resolved to. All fields are optional: an empty route means the
/// child inherits the parent's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DelegationRoute {
    pub model: Option<String>,
    pub provider: Option<String>,
    /// Refused in Phoenix: children route through configured `[[models]]` entries,
    /// never ad-hoc endpoints.
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub request_overrides: Option<BTreeMap<String, Value>>,
    pub reasoning_effort: Option<String>,
    pub service_tier: Option<ServiceTier>,
    pub fallback_providers: Option<Vec<String>>,
    pub label: Option<String>,
    /// The backend that produced this route.
    pub backend: String,
}

impl DelegationRoute {
    /// The report a child result carries. The default backend with no label reports
    /// nothing — an unlabelled default child is indistinguishable from the parent.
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

    /// The report for a task that was refused before a child could start.
    pub fn refused_report(&self) -> Value {
        let mut report = self.report().unwrap_or(json!({ "backend": self.backend }));
        report["refused"] = json!(true);
        report
    }
}

/// The task payload a provider routes: the core fields plus the provider's own
/// declared parameters (never overwriting `index`).
#[derive(Debug, Clone)]
pub struct DelegationTaskInput {
    pub goal: String,
    pub context: String,
    pub index: usize,
    pub parameters: BTreeMap<String, Value>,
}

/// A pluggable delegation backend: it turns tasks into routes.
///
/// Everything crossing the trait is plain JSON data, so a provider can run in-process
/// now and host-isolated later. Implementations must be deterministic for a given
/// configuration: [`DelegationProvider::task_parameters`] and
/// [`DelegationProvider::description`] feed the cached `delegate_task` schema.
pub trait DelegationProvider: Send + Sync {
    /// The stable short id, lowercase: the `delegation.backends.<name>` key.
    fn name(&self) -> &str;

    fn display_name(&self) -> &str {
        self.name()
    }

    /// One user-facing line for backend pickers. Never shown to the model.
    fn summary(&self) -> String {
        String::new()
    }

    /// Whether this backend can run here. Must not make network calls; `false` fails
    /// delegation closed with [`DelegationProvider::unavailable_reason`].
    fn is_available(&self) -> bool {
        true
    }

    /// The user-facing fix when the backend cannot run.
    fn unavailable_reason(&self) -> String {
        String::new()
    }

    /// Extra per-task JSON-schema properties `{name: schema}` merged into the
    /// `delegate_task` task parameters. Names must match `^[a-z][a-z0-9_]{0,63}$` and
    /// are refused when reserved. Called only at schema-build time.
    fn task_parameters(
        &self,
        _settings: Option<&toml_deps::Settings>,
    ) -> Result<BTreeMap<String, Value>, DelegationRouteError> {
        Ok(BTreeMap::new())
    }

    /// Optional guidance appended to the `delegate_task` description.
    fn description(&self, _settings: Option<&toml_deps::Settings>) -> String {
        String::new()
    }

    /// Return the route for one task. Raise [`DelegationRouteError`] to refuse the
    /// task; anything else fails the whole call.
    fn route_task(
        &self,
        task: &DelegationTaskInput,
        config: &DelegationConfig,
    ) -> Result<DelegationRoute, DelegationRouteError>;
}

/// The bundled default strategy: every child runs on `delegation.model` /
/// `delegation.provider` when set, else inherits the parent's route.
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

/// Bridging types so the trait does not depend on a config value type directly.
pub mod toml_deps {
    /// A backend's settings block, handed over verbatim.
    pub type Settings = toml::Value;
}

/// A name-keyed registry of delegation providers.
///
/// Names are normalized with `trim().to_lowercase()`, the same normalization Hermes
/// uses, so `delegation.backend = "Advanced"` and a provider named `advanced` agree.
/// Re-registering a name replaces the earlier provider (hot reload); the bundled
/// `default` is always present.
#[derive(Default)]
pub struct DelegationRegistry {
    providers: RwLock<HashMap<String, Arc<dyn DelegationProvider>>>,
}

impl DelegationRegistry {
    pub fn new() -> Self {
        let registry = Self::default();
        registry.register(Arc::new(DefaultDelegationProvider));
        registry
    }

    pub fn register(&self, provider: Arc<dyn DelegationProvider>) {
        let key = provider.name().trim().to_lowercase();
        self.providers
            .write()
            .expect("delegation registry lock poisoned")
            .insert(key, provider);
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn DelegationProvider>> {
        let key = name.trim().to_lowercase();
        self.providers
            .read()
            .expect("delegation registry lock poisoned")
            .get(&key)
            .cloned()
    }

    pub fn list_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .providers
            .read()
            .expect("delegation registry lock poisoned")
            .keys()
            .cloned()
            .collect();
        names.sort();
        names
    }

    /// The picker-facing row for one backend.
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

    /// The provider an active delegation must route through, or the fail-closed
    /// reason no child may start. An unusable backend is never silently skipped.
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
        // `backend_info` proved the provider exists and is usable.
        self.get(name).ok_or_else(|| {
            DelegationRouteError(format!("{} No subagent was started.", info.reason))
        })
    }
}

/// The picker-facing description of one backend.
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

/// The process-wide registry. Plugins register providers here; the bundled default
/// is installed on first access.
pub fn global_registry() -> &'static DelegationRegistry {
    static REGISTRY: OnceLock<DelegationRegistry> = OnceLock::new();
    REGISTRY.get_or_init(DelegationRegistry::new)
}

/// The resolved outcome for one task: a route, or the refusal that parked it.
#[derive(Debug, Clone)]
pub struct TaskRoute {
    pub route: DelegationRoute,
    /// Set when the task was refused before a child could start.
    pub error: Option<String>,
}

impl TaskRoute {
    /// The entry a refused task contributes to a batch result: status `error`, zero
    /// work, and the route marked `refused`.
    pub fn refused(&self) -> bool {
        self.error.is_some()
    }
}

/// The settings block one backend owns, if it configured one.
fn backend_settings<'a>(config: &'a DelegationConfig, name: &str) -> Option<&'a toml::Value> {
    config.backends.get(name)
}

/// The per-task parameters a backend declares, validated against the reserved
/// vocabulary. Called at schema-build time only.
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
        let valid = matches!(characters.next(), Some(first) if first.is_ascii_lowercase())
            && {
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
        cleaned.insert(name, schema);
    }
    Ok(cleaned)
}

/// Filter a provider's answer to the keys core understands.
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

/// Validate the route's reasoning effort: an unknown word refuses the task.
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

    /// A route without its own fallback chain inherits the delegation section's.
    fn inherit_fallback(&mut self, config: &DelegationConfig) {
        if self.fallback_providers.is_none() {
            self.fallback_providers = config.fallback_providers.clone();
        }
    }
}

/// The extra arguments a `delegate_task` call carried beyond the core fields.
#[derive(Debug, Clone, Default)]
pub struct DelegationCallArgs {
    /// The provider-declared parameter values, per task, keyed by task index.
    pub parameters: Vec<BTreeMap<String, Value>>,
}

/// Resolve every task in one `delegate_task` call to its route.
///
/// Returns one [`TaskRoute`] per task, in order, plus the whole-call error when the
/// backend itself cannot run. A refused task carries `error`; its siblings still
/// resolve. `pinned_backend` is the backend the session's `delegate_task` schema was
/// built from; when set it wins over the configured backend, so a config edit never
/// reroutes a session mid-flight.
pub fn resolve_task_routes(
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
    let provider = match global_registry().active_provider(&effective) {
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
        let route = route_one(
            provider.as_ref(),
            task,
            &effective,
            &declared,
            &backend,
        );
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
    // A task parameter the session's backend does not declare is refused before it
    // reaches the provider, naming the fix.
    for (name, value) in &task.parameters {
        if value.is_null() {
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
        // An `enum` in the declared schema is enforced by core before the provider
        // sees the task.
        if let Some(options) = declared
            .get(name)
            .and_then(|schema| schema.get("enum"))
            .and_then(Value::as_array)
        {
            let allowed = options.contains(value);
            if !allowed {
                let words = options
                    .iter()
                    .map(|option| match option {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                return TaskRoute {
                    route: DelegationRoute {
                        backend: backend.into(),
                        ..Default::default()
                    },
                    error: Some(format!(
                        "Task {}: '{name}' must be one of {words} (got {value}).",
                        task.index
                    )),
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
            route.inherit_fallback(config);
            // Phoenix routes children through configured `[[models]]` entries: a
            // route naming an endpoint or request body of its own is refused
            // rather than silently ignored.
            if route.base_url.is_some()
                || route.api_key.is_some()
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
                        "Task {}: the route carries base_url/api_key/request_overrides, which \
                         Phoenix does not apply: children are routed through configured \
                         [[models]] entries. Remove those fields from the backend's route.",
                        task.index
                    )),
                };
            }
            TaskRoute {
                route,
                error: None,
            }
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

/// The task parameters a backend declares, for the `delegate_task` schema assembly.
pub fn schema_extension(config: &DelegationConfig) -> (BTreeMap<String, Value>, String) {
    let registry = global_registry();
    match registry.active_provider(config) {
        Ok(provider) => match declared_parameters(provider.as_ref(), config) {
            Ok(parameters) => {
                let settings = backend_settings(config, provider.name());
                (parameters, provider.description(settings))
            }
            Err(error) => {
                // A schema-build failure degrades gracefully: the tool keeps the base
                // schema and the failure surfaces at spawn time.
                tracing::warn!(%error, "delegation backend schema extension failed");
                (BTreeMap::new(), String::new())
            }
        },
        Err(error) => {
            tracing::warn!(%error, "delegation backend is unusable; the base schema is used");
            (BTreeMap::new(), String::new())
        }
    }
}

/// The runtime switch a session and the API share: the selected backend, the
/// per-session pins that keep live sessions on the backend their `delegate_task`
/// schema was built from, and the sessions that asked for an in-place rebuild.
///
/// A global switch applies to sessions from their next start. A session that asks
/// for `apply_now` gets its pin dropped, so its next `delegate_task` assembly
/// re-pins to the new backend — one deliberate prompt-cache break.
#[derive(Default)]
pub struct DelegationSwitch {
    backend: RwLock<String>,
    session_pins: std::sync::Mutex<HashMap<String, String>>,
    rebuild_requests: std::sync::Mutex<HashSet<String>>,
}

impl DelegationSwitch {
    pub fn new(initial: impl Into<String>) -> Self {
        let initial: String = initial.into();
        Self {
            backend: RwLock::new(initial.trim().to_lowercase()),
            session_pins: std::sync::Mutex::new(HashMap::new()),
            rebuild_requests: std::sync::Mutex::new(HashSet::new()),
        }
    }

    /// The currently selected backend name (normalized).
    pub fn current(&self) -> String {
        self.backend
            .read()
            .expect("delegation switch lock poisoned")
            .trim()
            .to_lowercase()
    }

    /// The backend one session routes on. The first call pins the session to the
    /// currently selected backend; later global switches do not reroute it. A
    /// pending rebuild request drops the pin first, so the session re-pins to the
    /// backend the switch now holds.
    pub fn pinned_for(&self, session_key: &str) -> String {
        if self.take_rebuild(session_key) {
            self.session_pins
                .lock()
                .expect("delegation pin lock poisoned")
                .remove(session_key);
        }
        let mut pins = self
            .session_pins
            .lock()
            .expect("delegation pin lock poisoned");
        pins.entry(session_key.to_string())
            .or_insert_with(|| self.current())
            .clone()
    }

    /// Drop a session's pin (used when the session ends or its tools are rebuilt).
    pub fn unpin(&self, session_key: &str) {
        self.session_pins
            .lock()
            .expect("delegation pin lock poisoned")
            .remove(session_key);
    }

    /// Select the global backend. The backend must be usable before anything is
    /// written: a switch to a broken backend is refused, never applied. Existing
    /// session pins are untouched — they keep the backend they were built from.
    pub fn set_backend(&self, name: &str) -> Result<(), String> {
        let key = name.trim().to_lowercase();
        let info = global_registry().backend_info(&key);
        if !info.available {
            return Err(info.reason);
        }
        *self
            .backend
            .write()
            .expect("delegation switch lock poisoned") = key;
        Ok(())
    }

    /// Ask for this session's tools to be rebuilt at its next turn (one-shot).
    pub fn request_rebuild(&self, session_key: &str) {
        self.rebuild_requests
            .lock()
            .expect("delegation rebuild lock poisoned")
            .insert(session_key.to_string());
    }

    /// Take the pending rebuild request for a session, if any (one-shot).
    pub fn take_rebuild(&self, session_key: &str) -> bool {
        self.rebuild_requests
            .lock()
            .expect("delegation rebuild lock poisoned")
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
        assert_eq!(ServiceTier::parse("fast").unwrap(), Some(ServiceTier::Priority));
        assert_eq!(
            ServiceTier::parse("priority").unwrap(),
            Some(ServiceTier::Priority)
        );
        assert_eq!(ServiceTier::parse("on").unwrap(), Some(ServiceTier::Priority));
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
        // The default backend with no label reports nothing.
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
        // Pin the default while the config names a broken backend: the session keeps
        // routing on the backend its tools were built from.
        let mut config = config();
        config.backend = "missing-backend".into();
        let (routes, error) = resolve_task_routes(&[task("x")], &config, Some(DEFAULT_BACKEND));
        assert!(error.is_none());
        assert_eq!(routes[0].route.backend, DEFAULT_BACKEND);
    }

    struct RefusingBackend;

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
                Err(DelegationRouteError("this backend only does deep runs".into()))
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
        // A non-default backend reports the route the child ran on.
        let report = routes[1].route.report().expect("labelled routes report");
        assert_eq!(report["backend"], json!("refusing"));
        assert_eq!(report["label"], json!("deep run"));

        // An enum miss is refused before the provider sees the task.
        let mut bad = task("look");
        bad.parameters.insert("depth".into(), json!("medium"));
        let (routes, error) = resolve_task_routes(&[bad], &config, None);
        assert!(error.is_none());
        assert!(routes[0].refused());
        assert!(
            routes[0].error.as_deref().unwrap().contains(
                "'depth' must be one of shallow, deep"
            ),
            "{:?}",
            routes[0].error
        );

        // An undeclared parameter is refused with the fix named.
        let mut undeclared = task("look");
        undeclared
            .parameters
            .insert("unknown_key".into(), json!(1));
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
        // A non-object answer refuses the task.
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
    fn a_session_pin_survives_a_global_switch_until_it_asks_for_a_rebuild() {
        global_registry().register(Arc::new(RefusingBackend));
        let switch = DelegationSwitch::new(DEFAULT_BACKEND);
        assert_eq!(switch.pinned_for("session-a"), DEFAULT_BACKEND);

        // The global switch moves; the pinned session does not.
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

        // A rebuild request re-pins the session at its next assembly.
        switch.request_rebuild("session-a");
        assert_eq!(switch.pinned_for("session-a"), "refusing");
    }
}
