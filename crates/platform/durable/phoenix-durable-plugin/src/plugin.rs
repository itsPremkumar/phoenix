use std::sync::Arc;

use phoenix_durable_agent::executor::ToolExecutor;
use phoenix_durable_agent::model::ModelClient;
use phoenix_durable_agent::{builtin_extension, tool_search_extension};
use phoenix_durable_core::env::{EnvFactory, SharedEnvFactory};
use phoenix_durable_core::harness::HarnessOptions;
use phoenix_durable_core::registry::Registry;
use phoenix_durable_core::{Harness, HarnessError};
use phoenix_durable_env::process::{ProcessEnv, DEFAULT_EXEC_TIMEOUT_MS};
use phoenix_durable_storage::{SurrealEndpoint, SurrealStorage};
use phoenix_plugins::{PhoenixPlugin, PluginContext, PluginManifest, PLUGIN_API_VERSION};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DurablePluginSettings {
    pub storage: String,
    pub path: String,
    pub url: Option<String>,
    pub namespace: String,
    pub database: String,
    pub read_only: bool,
    pub takeover: bool,
    pub workspace_root: String,
    /// Deadline for one bash-tool command, in milliseconds. The default is a
    /// safety net for a hung child, not a normal command budget.
    pub exec_timeout_ms: u64,
    pub enabled_extensions: Vec<String>,
}

impl Default for DurablePluginSettings {
    fn default() -> Self {
        Self {
            storage: "surreal".into(),
            path: "data/phoenix-durable".into(),
            url: None,
            namespace: "phoenix".into(),
            database: "durable".into(),
            read_only: false,
            takeover: false,
            workspace_root: ".".into(),
            exec_timeout_ms: DEFAULT_EXEC_TIMEOUT_MS,
            enabled_extensions: Vec::new(),
        }
    }
}

/// The plugin advertises `storage.durable` and the `durable.*` capabilities.
/// An in-memory backend would satisfy neither, so refuse it before a harness
/// is opened rather than silently returning a non-durable API (B5).
const NON_DURABLE_STORAGE_ERROR: &str =
    "durable storage kind `memory` is not durable; configure `surreal` instead";

fn ensure_durable_storage(kind: &str) -> Result<(), String> {
    if kind == "memory" {
        return Err(NON_DURABLE_STORAGE_ERROR.to_string());
    }
    Ok(())
}

impl DurablePluginSettings {
    /// Parse durable plugin settings from a JSON configuration object.
    ///
    /// # Errors
    /// Returns an error string if the JSON value does not match [`DurablePluginSettings`].
    pub fn from_value(value: &serde_json::Value) -> Result<Self, String> {
        serde_json::from_value(value.clone()).map_err(|e| format!("invalid durable settings: {e}"))
    }

    /// The validated bash-tool execution deadline. Zero or sub-second values
    /// are rejected so a command is never killed before it can start.
    fn exec_timeout_ms(&self) -> Result<u64, String> {
        if self.exec_timeout_ms < 1_000 {
            return Err("exec_timeout_ms must be at least 1000".into());
        }
        Ok(self.exec_timeout_ms)
    }

    /// Resolve the endpoint from the operator's settings or the shared
    /// endpoint config. There is no last-resort URL: without one of those the
    /// plugin refuses to activate instead of talking to a guessed listener.
    fn endpoint(&self) -> Result<SurrealEndpoint, String> {
        self.endpoint_with(configured_surreal_endpoint().as_deref())
    }

    fn endpoint_with(&self, configured: Option<&str>) -> Result<SurrealEndpoint, String> {
        const DEFAULT_PATH: &str = "data/phoenix-durable";
        if let Some(url) = self
            .url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .or_else(|| configured.map(str::trim).filter(|url| !url.is_empty()))
        {
            return Ok(SurrealEndpoint::Remote {
                url: url.to_string(),
            });
        }
        // Server-first: the durable plugin only joins the shared external
        // SurrealDB service. A file path is not a supported storage endpoint.
        if self.path != DEFAULT_PATH && !self.path.trim().is_empty() {
            return Err("local datastore paths are unsupported; configure the external SurrealDB `url` instead".into());
        }
        Err("no SurrealDB endpoint configured for the durable plugin; set the plugin's `url`, PHOENIX_SURREAL_ENDPOINT, or config/endpoints.json".into())
    }
}

/// Endpoint from the same source the server uses. This crate sits below
/// `phoenix-config`, so it reads the config file directly rather than guessing.
fn configured_surreal_endpoint() -> Option<String> {
    if let Ok(url) = std::env::var("PHOENIX_SURREAL_ENDPOINT") {
        if !url.trim().is_empty() {
            return Some(url.trim().to_string());
        }
    }
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(file) = std::env::var("PHOENIX_ENDPOINTS_FILE") {
        if !file.trim().is_empty() {
            paths.push(std::path::PathBuf::from(file));
        }
    }
    paths.push(std::path::PathBuf::from("config/endpoints.json"));
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("config/endpoints.json"));
        }
    }
    for path in paths {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        let host = value
            .get("host")
            .and_then(serde_json::Value::as_str)
            .filter(|host| !host.trim().is_empty());
        let port = value
            .get("surreal")
            .and_then(serde_json::Value::as_u64)
            .filter(|port| (1..=65535).contains(port));
        if let (Some(host), Some(port)) = (host, port) {
            return Some(format!("ws://{host}:{port}"));
        }
    }
    None
}

pub struct DurablePlugin {
    settings: DurablePluginSettings,
    model_client: Option<Arc<dyn ModelClient>>,
    harness: Arc<tokio::sync::Mutex<Option<Arc<Harness>>>>,
}

impl std::fmt::Debug for DurablePlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DurablePlugin")
            .field("settings", &self.settings)
            .field("has_model_client", &self.model_client.is_some())
            .finish_non_exhaustive()
    }
}

impl DurablePlugin {
    #[must_use]
    pub fn new(
        settings: DurablePluginSettings,
        model_client: Option<Arc<dyn ModelClient>>,
    ) -> Self {
        Self {
            settings,
            model_client,
            harness: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    pub async fn harness(&self) -> Option<Arc<Harness>> {
        self.harness.lock().await.clone()
    }

    /// Return the active durable harness handle.
    ///
    /// # Errors
    /// Returns [`HarnessError::Closed`] if the plugin has not been activated yet.
    pub async fn try_harness(&self) -> Result<Arc<Harness>, HarnessError> {
        self.harness
            .lock()
            .await
            .clone()
            .ok_or(HarnessError::Closed)
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for DurablePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new("phoenix.durable", env!("CARGO_PKG_VERSION"));
        manifest.category = Some(phoenix_plugins::PluginCategory::new("harness", "durable"));
        manifest.capabilities = vec![
            "durable.sessions".into(),
            "durable.watch".into(),
            "durable.tools".into(),
        ];
        manifest.requested_permissions = [
            "services.register".to_string(),
            "tools.register".to_string(),
            "storage.durable".to_string(),
        ]
        .into_iter()
        .collect();
        manifest.api_version = PLUGIN_API_VERSION;
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        // Fail before any service is registered: a non-durable backend must
        // never be reachable through this plugin's durable API.
        ensure_durable_storage(&self.settings.storage)?;
        let backend: Arc<dyn phoenix_durable_core::StorageBackend> =
            match self.settings.storage.as_str() {
                "surreal" => {
                    let storage = SurrealStorage::open(
                        self.settings.endpoint()?,
                        &self.settings.namespace,
                        &self.settings.database,
                    )
                    .await
                    .map_err(|e| format!("cannot open durable storage: {e}"))?;
                    let storage = if self.settings.read_only {
                        storage.read_only()
                    } else {
                        storage
                    };
                    Arc::new(storage)
                }
                // Kept as a second guard so the invariant is local to the
                // backend selection even if `activate` gains another caller.
                "memory" => return Err(NON_DURABLE_STORAGE_ERROR.to_string()),
                other => return Err(format!("unknown durable storage kind `{other}`")),
            };

        let registry = Arc::new(Registry::new());
        registry.install(builtin_extension());
        registry.install(phoenix_durable_ext::coding_tools_extension());
        registry.install(tool_search_extension());

        let services = phoenix_durable_core::ServiceMap::new();
        if let Some(model_client) = &self.model_client {
            services.put::<Arc<dyn ModelClient>>(Arc::new(model_client.clone()));
        }
        let env: Option<Arc<dyn EnvFactory>> = Some(Arc::new(SharedEnvFactory::new(
            ProcessEnv::shared_with_timeout(
                self.settings.workspace_root.clone(),
                self.settings.exec_timeout_ms()?,
            ),
        )));
        let executor = Arc::new(ToolExecutor::new(registry.clone(), env.clone()));

        let options = HarnessOptions {
            registry,
            services: {
                services.put::<Arc<ToolExecutor>>(Arc::new(executor));
                services
            },
            env,
            read_only: self.settings.read_only,
            takeover: self.settings.takeover,
            ..HarnessOptions::default()
        };
        let ctx = phoenix_durable_core::Ctx::background();
        let harness = Harness::open(backend, options, &ctx)
            .await
            .map_err(|e| format!("cannot open durable harness: {e}"))?;
        harness.resume();

        context
            .register_service("phoenix.durable.harness", harness.clone())
            .map_err(|e| e.to_string())?;
        for tool in coding_tool_adapters() {
            context.register_tool(tool).map_err(|e| e.to_string())?;
        }

        *self.harness.lock().await = Some(harness);
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        if let Some(harness) = self.harness.lock().await.as_ref() {
            if let Err(error) = harness
                .close(&phoenix_durable_core::Ctx::background())
                .await
            {
                tracing::warn!(%error, "durable harness close returned an error during deactivation");
            }
        }
        Ok(())
    }
}

fn coding_tool_adapters() -> Vec<Arc<dyn PhoenixToolAdapter>> {
    Vec::new()
}

trait PhoenixToolAdapter: phoenix_plugins::PhoenixTool {}
impl<T: phoenix_plugins::PhoenixTool> PhoenixToolAdapter for T {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_url_wins_over_the_shared_endpoint() -> Result<(), String> {
        let settings = DurablePluginSettings {
            url: Some("ws://surreal.example:9500".into()),
            ..DurablePluginSettings::default()
        };
        let endpoint = settings.endpoint_with(Some("ws://other.example:9600"))?;
        assert_eq!(endpoint.as_url(), "ws://surreal.example:9500");
        Ok(())
    }

    #[test]
    fn the_shared_endpoint_is_used_when_no_url_is_set() -> Result<(), String> {
        let settings = DurablePluginSettings::default();
        let endpoint = settings.endpoint_with(Some("ws://surreal.example:9500"))?;
        assert_eq!(endpoint.as_url(), "ws://surreal.example:9500");
        Ok(())
    }

    #[test]
    fn a_missing_endpoint_fails_closed() {
        let settings = DurablePluginSettings::default();
        let result = settings.endpoint_with(None);
        assert!(
            matches!(&result, Err(error) if error.contains("no SurrealDB endpoint configured")),
            "expected missing-endpoint error, got {result:?}"
        );
    }

    #[test]
    fn a_local_path_is_not_accepted_as_a_durable_endpoint() {
        let settings = DurablePluginSettings {
            path: "operator-selected-local-path".into(),
            ..DurablePluginSettings::default()
        };
        let result = settings.endpoint_with(None);
        assert!(
            matches!(&result, Err(error) if error.contains("local datastore paths are unsupported")),
            "expected local-path rejection, got {result:?}"
        );
    }

    #[test]
    fn the_memory_backend_is_refused_as_non_durable() {
        let result = ensure_durable_storage("memory");
        assert!(
            matches!(&result, Err(error) if error.contains("not durable") && error.contains("surreal")),
            "expected non-durable memory rejection naming surreal, got {result:?}"
        );
        assert!(
            ensure_durable_storage(&DurablePluginSettings::default().storage).is_ok(),
            "the production default stays valid"
        );
    }
}
