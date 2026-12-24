//! Staged plugin reloads: one versioned layer per plugin tree, published whole.
//!
//! A loaded plugin version is a [`PluginLayer`] whose name is
//! `{plugin_id}@{fingerprint}`, where the fingerprint is a deterministic
//! SHA-256 over the tree's sorted file paths and file bytes. A reload builds
//! the complete registration set of the new version in isolation first; only
//! when it is complete is the registry entry swapped, under one lock. The
//! previous layer stays in the registry, so a caller that already holds its
//! `Arc` keeps a working version, and a failed reload never removes the live
//! one.
//!
//! This is deliberately self-contained. `PluginHost` and `ExternalPluginHost`
//! register by plugin id into shared stores that cannot be swapped per version
//! yet, so the existing loaders can adopt this module one registration point
//! at a time.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use thiserror::Error;

use crate::declarative::DeclarativePlugin;
use crate::manifest::hash_directory;
use crate::registry::PackageManifest;
use crate::reload_order::{dependency_order, OrderError};
use crate::{is_valid_plugin_id, ApiRouteContribution, PhoenixPlugin, PhoenixTool, PluginManifest};

/// The manifest file of a registry package (`phoenix-plugin.json`).
const PACKAGE_MANIFEST_FILE: &str = crate::registry::MANIFEST_FILE;

/// The manifest file of a hosted external plugin (`plugin.toml`).
const EXTERNAL_MANIFEST_FILE: &str = crate::manifest::MANIFEST_FILE;

/// The content fingerprint of one plugin tree: SHA-256 over its sorted
/// relative file paths and file bytes.
///
/// The hash is deterministic for a given set of files, independent of the
/// order they were written or read in. Build output (`.git`, `target`,
/// `node_modules`) is not plugin content and is skipped, and symbolic links
/// are refused rather than followed outside the tree.
///
/// # Errors
///
/// Returns a message when the tree cannot be walked or a file cannot be read.
pub fn fingerprint_plugin_tree(root: &Path) -> Result<String, String> {
    hash_directory(root).map_err(|error| error.to_string())
}

/// Why a reload did not apply.
#[derive(Debug, Error)]
pub enum ReloadError {
    #[error("`{0}` is not a valid plugin id")]
    InvalidId(String),
    #[error("the source for plugin `{plugin}` could not be read: {reason}")]
    Source { plugin: String, reason: String },
    #[error("plugin `{plugin}` could not be staged: {reason}")]
    Registration { plugin: String, reason: String },
}

/// What a successful reload did to the live registry entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadOutcome {
    /// The tree's fingerprint matched the live layer; nothing was reloaded.
    Unchanged,
    /// A different version replaced the live layer.
    Replaced { from: String, to: String },
    /// The plugin had no live layer and one was published.
    Added,
}

/// A complete registration set produced from one plugin tree, before it is
/// published as a [`PluginLayer`].
pub struct PluginRegistration {
    plugin: Arc<dyn PhoenixPlugin>,
    tools: Vec<Arc<dyn PhoenixTool>>,
    routes: Vec<ApiRouteContribution>,
    service_names: Vec<String>,
}

impl std::fmt::Debug for PluginRegistration {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginRegistration")
            .field("plugin", &self.plugin.manifest().id)
            .field("tools", &self.tools.len())
            .field("routes", &self.routes.len())
            .field("service_names", &self.service_names)
            .finish()
    }
}

impl PluginRegistration {
    pub fn new(plugin: Arc<dyn PhoenixPlugin>) -> Self {
        Self {
            plugin,
            tools: Vec::new(),
            routes: Vec::new(),
            service_names: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_tools(mut self, tools: Vec<Arc<dyn PhoenixTool>>) -> Self {
        self.tools = tools;
        self
    }

    #[must_use]
    pub fn with_routes(mut self, routes: Vec<ApiRouteContribution>) -> Self {
        self.routes = routes;
        self
    }

    #[must_use]
    pub fn with_service_names(mut self, service_names: Vec<String>) -> Self {
        self.service_names = service_names;
        self
    }

    #[must_use]
    pub fn plugin(&self) -> &Arc<dyn PhoenixPlugin> {
        &self.plugin
    }

    #[must_use]
    pub fn tools(&self) -> &[Arc<dyn PhoenixTool>] {
        &self.tools
    }

    #[must_use]
    pub fn routes(&self) -> &[ApiRouteContribution] {
        &self.routes
    }

    #[must_use]
    pub fn service_names(&self) -> &[String] {
        &self.service_names
    }
}

/// One immutable, fingerprinted version of a plugin and everything it
/// registered.
///
/// Layers are shared through `Arc`: publishing a newer layer never mutates or
/// invalidates an older one, so callers that already hold it keep running the
/// version they loaded.
#[derive(Clone)]
pub struct PluginLayer {
    plugin_id: String,
    fingerprint: String,
    layer_name: String,
    manifest: PluginManifest,
    plugin: Arc<dyn PhoenixPlugin>,
    tools: Vec<Arc<dyn PhoenixTool>>,
    routes: Vec<ApiRouteContribution>,
    service_names: Vec<String>,
}

impl PluginLayer {
    fn stage(
        plugin_id: &str,
        fingerprint: &str,
        registration: PluginRegistration,
    ) -> Result<Self, ReloadError> {
        let manifest = registration.plugin.manifest();
        if manifest.id != plugin_id {
            return Err(ReloadError::Registration {
                plugin: plugin_id.to_string(),
                reason: format!(
                    "the registration declares plugin `{}` instead of `{plugin_id}`",
                    manifest.id
                ),
            });
        }
        crate::validate_manifest(&manifest).map_err(|error| ReloadError::Registration {
            plugin: plugin_id.to_string(),
            reason: error.to_string(),
        })?;
        let mut tool_names = BTreeSet::new();
        for tool in &registration.tools {
            if tool.plugin_id() != plugin_id {
                return Err(ReloadError::Registration {
                    plugin: plugin_id.to_string(),
                    reason: format!(
                        "the tool `{}` claims owner `{}`",
                        tool.spec().name,
                        tool.plugin_id()
                    ),
                });
            }
            let name = tool.spec().name;
            if !tool_names.insert(name.clone()) {
                return Err(ReloadError::Registration {
                    plugin: plugin_id.to_string(),
                    reason: format!("the tool `{name}` is registered twice"),
                });
            }
        }
        let mut route_namespaces = BTreeSet::new();
        for route in &registration.routes {
            if route.plugin_id() != plugin_id {
                return Err(ReloadError::Registration {
                    plugin: plugin_id.to_string(),
                    reason: format!(
                        "the route `{}` claims owner `{}`",
                        route.namespace(),
                        route.plugin_id()
                    ),
                });
            }
            let namespace = route.namespace().to_string();
            if !route_namespaces.insert(namespace.clone()) {
                return Err(ReloadError::Registration {
                    plugin: plugin_id.to_string(),
                    reason: format!("the route `{namespace}` is registered twice"),
                });
            }
        }
        let mut service_names = BTreeSet::new();
        for name in &registration.service_names {
            if !service_names.insert(name.clone()) {
                return Err(ReloadError::Registration {
                    plugin: plugin_id.to_string(),
                    reason: format!("the service `{name}` is registered twice"),
                });
            }
        }
        Ok(Self {
            plugin_id: plugin_id.to_string(),
            fingerprint: fingerprint.to_string(),
            layer_name: format!("{plugin_id}@{fingerprint}"),
            manifest,
            plugin: registration.plugin,
            tools: registration.tools,
            routes: registration.routes,
            service_names: registration.service_names,
        })
    }

    #[must_use]
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// The versioned name of this layer: the plugin id plus its fingerprint.
    #[must_use]
    pub fn layer_name(&self) -> &str {
        &self.layer_name
    }

    #[must_use]
    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    #[must_use]
    pub fn plugin(&self) -> &Arc<dyn PhoenixPlugin> {
        &self.plugin
    }

    #[must_use]
    pub fn tools(&self) -> &[Arc<dyn PhoenixTool>] {
        &self.tools
    }

    #[must_use]
    pub fn routes(&self) -> &[ApiRouteContribution] {
        &self.routes
    }

    #[must_use]
    pub fn service_names(&self) -> &[String] {
        &self.service_names
    }
}

impl std::fmt::Debug for PluginLayer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginLayer")
            .field("plugin_id", &self.plugin_id)
            .field("fingerprint", &self.fingerprint)
            .field("layer_name", &self.layer_name)
            .field("manifest", &self.manifest)
            .field("plugin", &self.plugin.manifest().id)
            .field("tools", &self.tools.len())
            .field("routes", &self.routes.len())
            .field("services", &self.service_names.len())
            .finish()
    }
}

/// Builds one plugin version from its source directory.
///
/// A loader is the boundary an existing plugin loader (the in-process host,
/// the external process host, the package registry) implements to become
/// reloadable. It must return either a complete registration set or an error;
/// the reloader publishes nothing from a partial set.
pub trait PluginLoader: Send + Sync {
    /// Build the registration set for `plugin_id` from `directory`.
    ///
    /// # Errors
    ///
    /// Returns a message when the plugin cannot be loaded or its registration
    /// set is incomplete.
    fn load(&self, plugin_id: &str, directory: &Path) -> Result<PluginRegistration, String>;

    /// Plugin ids available under `root`, in stable order. The default lists
    /// directories carrying either a registry package or an external plugin
    /// manifest; a loader with a different layout overrides it.
    fn discover(&self, root: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(root) else {
            return Vec::new();
        };
        let mut ids = entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| {
                let path = entry.path();
                path.join(PACKAGE_MANIFEST_FILE).is_file()
                    || path.join(EXTERNAL_MANIFEST_FILE).is_file()
            })
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect::<Vec<_>>();
        ids.sort();
        ids
    }
}

/// Adapts a closure to [`PluginLoader`], for hosts and tests that build their
/// registration set inline.
pub struct FnPluginLoader<F>(F);

impl<F> std::fmt::Debug for FnPluginLoader<F> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FnPluginLoader")
            .finish_non_exhaustive()
    }
}

impl<F> FnPluginLoader<F>
where
    F: Fn(&str, &Path) -> Result<PluginRegistration, String> + Send + Sync,
{
    pub fn new(load: F) -> Self {
        Self(load)
    }
}

impl<F> PluginLoader for FnPluginLoader<F>
where
    F: Fn(&str, &Path) -> Result<PluginRegistration, String> + Send + Sync,
{
    fn load(&self, plugin_id: &str, directory: &Path) -> Result<PluginRegistration, String> {
        (self.0)(plugin_id, directory)
    }
}

/// Loads registry packages (`phoenix-plugin.json`) as declarative plugins.
///
/// Root a [`PluginReloader`] at [`crate::Registry::packages_dir`] to reload
/// the packages a registry installed.
#[derive(Debug)]
pub struct PackagePluginLoader;

impl PluginLoader for PackagePluginLoader {
    fn load(&self, plugin_id: &str, directory: &Path) -> Result<PluginRegistration, String> {
        let manifest = PackageManifest::read(directory).map_err(|error| error.to_string())?;
        if manifest.id != plugin_id {
            return Err(format!(
                "the package in `{}` is `{}`, not `{plugin_id}`",
                directory.display(),
                manifest.id
            ));
        }
        let plugin = DeclarativePlugin::new(manifest);
        let tools = plugin.tool_runners();
        Ok(PluginRegistration::new(Arc::new(plugin)).with_tools(tools))
    }
}

#[derive(Debug, Default)]
struct ReloaderState {
    /// Plugin id -> the layer currently serving it.
    live: BTreeMap<String, String>,
    /// Layer name -> every layer ever published in this process. Old layers
    /// are never dropped here: an object built from one keeps importing its
    /// own version, like a module registry keeps an old package.
    layers: BTreeMap<String, Arc<PluginLayer>>,
}

/// Publishes fingerprinted plugin layers atomically.
///
/// One reloader owns the registry for a plugin root. Reloads are serialized
/// around the publish: staging runs without the lock, and the registry entry
/// is swapped only after the new layer is complete. Readers always see either
/// the old layer or the new one, never a partial set.
pub struct PluginReloader {
    root: PathBuf,
    loader: Arc<dyn PluginLoader>,
    state: Mutex<ReloaderState>,
}

impl std::fmt::Debug for PluginReloader {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginReloader")
            .field("root", &self.root)
            .field("loader", &format_args!("dyn PluginLoader"))
            .field("state", &self.state)
            .finish()
    }
}

impl PluginReloader {
    /// Creates a reloader over `root`, the directory holding one plugin tree
    /// per plugin id. Tests inject a temporary directory here.
    pub fn new(root: impl Into<PathBuf>, loader: Arc<dyn PluginLoader>) -> Self {
        Self {
            root: root.into(),
            loader,
            state: Mutex::new(ReloaderState::default()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The layer currently serving `plugin_id`, if any.
    pub fn layer(&self, plugin_id: &str) -> Option<Arc<PluginLayer>> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let name = state.live.get(plugin_id)?;
        state.layers.get(name).cloned()
    }

    /// Any published layer by its versioned name, including versions that are
    /// no longer live. This is how a caller holding only a layer name (rather
    /// than an `Arc`) reaches an old version.
    pub fn layer_by_name(&self, layer_name: &str) -> Option<Arc<PluginLayer>> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.layers.get(layer_name).cloned()
    }

    /// Ids with a live layer, in stable order.
    pub fn live_plugin_ids(&self) -> Vec<String> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.live.keys().cloned().collect()
    }

    /// The number of layers published in this process, including versions
    /// that are no longer live.
    pub fn published_layer_count(&self) -> usize {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.layers.len()
    }

    /// Reloads one plugin from its tree.
    ///
    /// The tree is fingerprinted first; an unchanged fingerprint is
    /// [`ReloadOutcome::Unchanged`] and never re-runs the loader. Otherwise the
    /// loader builds the complete new registration set, and only then is the
    /// registry entry swapped. On any error the live layer is untouched and
    /// `plugin.reload.failed` is emitted.
    ///
    /// # Errors
    ///
    /// Returns [`ReloadError`] when the id is invalid, the tree cannot be
    /// fingerprinted or read, the loader fails, the registration is invalid, or
    /// the tree changed while it was being staged.
    pub fn reload(&self, plugin_id: &str) -> Result<ReloadOutcome, ReloadError> {
        let outcome = self.reload_inner(plugin_id);
        if let Err(error) = &outcome {
            tracing::error!(
                event = "plugin.reload.failed",
                plugin = %plugin_id,
                reason = %error,
            );
        }
        outcome
    }

    fn reload_inner(&self, plugin_id: &str) -> Result<ReloadOutcome, ReloadError> {
        if !is_valid_plugin_id(plugin_id) {
            return Err(ReloadError::InvalidId(plugin_id.to_string()));
        }
        let directory = self.root.join(plugin_id);
        let fingerprint =
            fingerprint_plugin_tree(&directory).map_err(|reason| ReloadError::Source {
                plugin: plugin_id.to_string(),
                reason,
            })?;
        if self
            .layer(plugin_id)
            .is_some_and(|layer| layer.fingerprint == fingerprint)
        {
            return Ok(ReloadOutcome::Unchanged);
        }

        // Staging: build the whole registration set without holding the
        // publish lock. A panicking loader is a failed reload, not a crash.
        let staged = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let registration = self.loader.load(plugin_id, &directory).map_err(|reason| {
                ReloadError::Registration {
                    plugin: plugin_id.to_string(),
                    reason,
                }
            })?;
            PluginLayer::stage(plugin_id, &fingerprint, registration)
        }));
        let layer = Arc::new(match staged {
            Ok(result) => result?,
            Err(payload) => {
                return Err(ReloadError::Registration {
                    plugin: plugin_id.to_string(),
                    reason: panic_message(payload.as_ref()),
                })
            }
        });

        // The layer is named after the fingerprint it was staged from. If the
        // tree moved while the loader ran, that name would lie about the
        // registrations inside it, so refuse the publish instead.
        let after_staging =
            fingerprint_plugin_tree(&directory).map_err(|reason| ReloadError::Source {
                plugin: plugin_id.to_string(),
                reason,
            })?;
        if after_staging != fingerprint {
            return Err(ReloadError::Source {
                plugin: plugin_id.to_string(),
                reason: "the plugin tree changed while it was being staged".to_string(),
            });
        }

        // Publish: swap the live entry for the complete layer in one step.
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = state
            .live
            .get(plugin_id)
            .and_then(|name| state.layers.get(name))
            .cloned();
        if previous
            .as_ref()
            .is_some_and(|previous| previous.fingerprint == fingerprint)
        {
            // Another thread published this version while we staged.
            return Ok(ReloadOutcome::Unchanged);
        }
        state.layers.insert(layer.layer_name.clone(), layer.clone());
        state
            .live
            .insert(plugin_id.to_string(), layer.layer_name.clone());
        drop(state);

        let outcome = if let Some(previous) = &previous {
            tracing::info!(
                event = "plugin.reload.applied",
                plugin = %plugin_id,
                from = %previous.fingerprint,
                to = %layer.fingerprint,
                layer = %layer.layer_name,
            );
            ReloadOutcome::Replaced {
                from: previous.fingerprint.clone(),
                to: layer.fingerprint.clone(),
            }
        } else {
            tracing::info!(
                event = "plugin.reload.applied",
                plugin = %plugin_id,
                from = "none",
                to = %layer.fingerprint,
                layer = %layer.layer_name,
            );
            ReloadOutcome::Added
        };
        Ok(outcome)
    }

    /// Every discovered and currently live plugin id, sorted and deduplicated.
    fn all_plugin_ids(&self) -> Vec<String> {
        let mut ids = self.loader.discover(&self.root);
        ids.extend(self.live_plugin_ids());
        ids.sort();
        ids.dedup();
        ids
    }

    /// The order a full reload visits plugins in: every plugin after the
    /// plugins it depends on, and ties in lexicographic order.
    ///
    /// Dependencies come from the manifests of the live layers, filtered to
    /// ids that are part of this reload; a dependency on a plugin that is not
    /// installed is ignored.
    ///
    /// # Errors
    ///
    /// Returns [`OrderError::Cycle`] when the live dependency graph has a
    /// cycle, so the caller can fall back to a plain sorted reload.
    pub fn reload_order(&self) -> Result<Vec<String>, OrderError> {
        let ids = self.all_plugin_ids();
        self.order_plugin_ids(&ids)
    }

    /// Orders an already discovered id list by the live dependency graph.
    fn order_plugin_ids(&self, ids: &[String]) -> Result<Vec<String>, OrderError> {
        let known: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        // Hold the lock only while reading the manifests, never across a
        // reload: a reload takes the same lock to publish.
        let dependencies = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state
                .live
                .iter()
                .filter_map(|(id, layer_name)| {
                    let layer = state.layers.get(layer_name)?;
                    let dependencies = layer
                        .manifest()
                        .dependencies
                        .iter()
                        .filter(|dependency| known.contains(dependency.as_str()))
                        .cloned()
                        .collect::<Vec<_>>();
                    Some((id.clone(), dependencies))
                })
                .collect::<BTreeMap<String, Vec<String>>>()
        };
        dependency_order(ids, &dependencies)
    }

    /// Reloads every discovered plugin and every currently live plugin,
    /// dependencies before dependents. One failing plugin does not stop the
    /// others; each id maps to its own outcome.
    ///
    /// A dependency cycle cannot be ordered, so it falls back to the plain
    /// sorted id order and still gives every id exactly one outcome.
    pub fn reload_all(&self) -> BTreeMap<String, Result<ReloadOutcome, ReloadError>> {
        let ids = self.all_plugin_ids();
        let ordered = match self.order_plugin_ids(&ids) {
            Ok(ordered) => ordered,
            Err(error) => {
                tracing::warn!(event = "plugin.reload.order_fallback", reason = %error);
                ids
            }
        };
        ordered
            .into_iter()
            .map(|id| {
                let outcome = self.reload(&id);
                (id, outcome)
            })
            .collect()
    }
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "the plugin registration panicked".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{DeclarativeTool, ToolKind};
    use async_trait::async_trait;
    use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::tempdir;

    struct TestPlugin {
        manifest: PluginManifest,
    }

    #[async_trait]
    impl PhoenixPlugin for TestPlugin {
        fn manifest(&self) -> PluginManifest {
            self.manifest.clone()
        }

        async fn activate(&self, _context: crate::PluginContext) -> Result<(), String> {
            Ok(())
        }
    }

    struct TestTool {
        owner: String,
        name: String,
        payload: String,
    }

    #[async_trait]
    impl PhoenixTool for TestTool {
        fn plugin_id(&self) -> &str {
            &self.owner
        }

        fn spec(&self) -> ToolSpec {
            ToolSpec::new(
                &self.name,
                "a staged test tool",
                json!({"type": "object"}),
                RiskLevel::ReadOnly,
            )
        }

        async fn execute(&self, _arguments: &Value) -> ToolOutput {
            ToolOutput::ok(self.payload.clone())
        }
    }

    fn write_plugin(root: &Path, id: &str, source: &str) {
        let directory = root.join(id);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(EXTERNAL_MANIFEST_FILE), source).unwrap();
    }

    fn load_plugin(plugin_id: &str, directory: &Path) -> Result<PluginRegistration, String> {
        load_plugin_with_dependencies(plugin_id, directory, &[])
    }

    fn load_plugin_with_dependencies(
        plugin_id: &str,
        directory: &Path,
        dependencies: &[&str],
    ) -> Result<PluginRegistration, String> {
        let source = std::fs::read_to_string(directory.join(EXTERNAL_MANIFEST_FILE))
            .map_err(|error| error.to_string())?;
        if source.contains("broken") {
            return Err("the plugin source does not compile".into());
        }
        let mut manifest = PluginManifest::new(plugin_id, source.trim());
        manifest.dependencies = dependencies.iter().map(|id| (*id).to_string()).collect();
        let plugin: Arc<dyn PhoenixPlugin> = Arc::new(TestPlugin { manifest });
        let tool: Arc<dyn PhoenixTool> = Arc::new(TestTool {
            owner: plugin_id.to_string(),
            name: format!("{plugin_id}.tool"),
            payload: source.trim().to_string(),
        });
        let route =
            ApiRouteContribution::new(plugin_id, format!("/api/plugins/{plugin_id}/v1"), ())
                .unwrap();
        Ok(PluginRegistration::new(plugin)
            .with_tools(vec![tool])
            .with_routes(vec![route])
            .with_service_names(vec![format!("{plugin_id}.service")]))
    }

    fn loader() -> Arc<dyn PluginLoader> {
        Arc::new(FnPluginLoader::new(load_plugin))
    }

    fn loader_with_counter(loads: Arc<AtomicUsize>) -> Arc<dyn PluginLoader> {
        Arc::new(FnPluginLoader::new(
            move |plugin_id: &str, directory: &Path| {
                loads.fetch_add(1, Ordering::SeqCst);
                load_plugin(plugin_id, directory)
            },
        ))
    }

    /// A loader that records the id of every tree it is asked to load, and
    /// stages each plugin with the dependencies the test declares for it.
    fn recording_loader(
        recorded: Arc<Mutex<Vec<String>>>,
        dependencies: BTreeMap<String, Vec<String>>,
    ) -> Arc<dyn PluginLoader> {
        Arc::new(FnPluginLoader::new(
            move |plugin_id: &str, directory: &Path| {
                recorded
                    .lock()
                    .map_err(|_| "the recorded load order lock is poisoned")?
                    .push(plugin_id.to_string());
                let declared = dependencies.get(plugin_id).cloned().unwrap_or_default();
                let declared = declared.iter().map(String::as_str).collect::<Vec<_>>();
                load_plugin_with_dependencies(plugin_id, directory, &declared)
            },
        ))
    }

    #[test]
    fn the_first_load_adds_a_layer() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let reloader = PluginReloader::new(root.path(), loader());

        assert_eq!(
            reloader.reload("acme.status").unwrap(),
            ReloadOutcome::Added
        );

        let layer = reloader.layer("acme.status").unwrap();
        let fingerprint = fingerprint_plugin_tree(&root.path().join("acme.status")).unwrap();
        assert_eq!(layer.fingerprint(), fingerprint);
        assert_eq!(layer.layer_name(), format!("acme.status@{fingerprint}"));
        assert_eq!(layer.plugin_id(), "acme.status");
        assert_eq!(layer.manifest().version, "v1");
        assert_eq!(layer.tools().len(), 1);
        assert_eq!(layer.routes().len(), 1);
        assert_eq!(layer.service_names(), &["acme.status.service".to_string()]);
        assert_eq!(
            reloader
                .layer_by_name(layer.layer_name())
                .unwrap()
                .fingerprint(),
            fingerprint
        );
        assert_eq!(reloader.live_plugin_ids(), vec!["acme.status".to_string()]);
    }

    #[test]
    fn an_unchanged_tree_is_not_reloaded() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let loads = Arc::new(AtomicUsize::new(0));
        let reloader = PluginReloader::new(root.path(), loader_with_counter(loads.clone()));

        assert_eq!(
            reloader.reload("acme.status").unwrap(),
            ReloadOutcome::Added
        );
        let first = reloader.layer("acme.status").unwrap();
        assert_eq!(
            reloader.reload("acme.status").unwrap(),
            ReloadOutcome::Unchanged
        );

        assert_eq!(loads.load(Ordering::SeqCst), 1, "the loader must not rerun");
        assert!(Arc::ptr_eq(&first, &reloader.layer("acme.status").unwrap()));
    }

    #[test]
    fn changed_files_replace_the_layer() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let reloader = PluginReloader::new(root.path(), loader());
        reloader.reload("acme.status").unwrap();
        let first = reloader.layer("acme.status").unwrap();

        write_plugin(root.path(), "acme.status", "v2");
        let outcome = reloader.reload("acme.status").unwrap();

        let ReloadOutcome::Replaced { from, to } = outcome else {
            panic!("a changed tree must replace the layer");
        };
        assert_eq!(from, first.fingerprint());
        let live = reloader.layer("acme.status").unwrap();
        assert_eq!(to, live.fingerprint());
        assert_ne!(live.layer_name(), first.layer_name());
        assert_eq!(live.manifest().version, "v2");
        assert_eq!(
            reloader
                .layer_by_name(first.layer_name())
                .unwrap()
                .manifest()
                .version,
            "v1",
            "the previous version stays in the registry"
        );
    }

    #[test]
    fn a_broken_registration_keeps_the_previous_layer_live() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let reloader = PluginReloader::new(root.path(), loader());
        reloader.reload("acme.status").unwrap();
        let previous = reloader.layer("acme.status").unwrap();

        write_plugin(root.path(), "acme.status", "broken");
        let error = reloader.reload("acme.status").unwrap_err();

        assert!(matches!(
            error,
            ReloadError::Registration { plugin, .. } if plugin == "acme.status"
        ));
        let live = reloader.layer("acme.status").unwrap();
        assert!(Arc::ptr_eq(&previous, &live));
        assert_eq!(live.manifest().version, "v1");
    }

    #[test]
    fn a_missing_source_keeps_the_previous_layer_live() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let reloader = PluginReloader::new(root.path(), loader());
        reloader.reload("acme.status").unwrap();
        let previous = reloader.layer("acme.status").unwrap();

        std::fs::remove_dir_all(root.path().join("acme.status")).unwrap();
        let error = reloader.reload("acme.status").unwrap_err();

        assert!(matches!(
            error,
            ReloadError::Source { plugin, .. } if plugin == "acme.status"
        ));
        assert!(Arc::ptr_eq(
            &previous,
            &reloader.layer("acme.status").unwrap()
        ));
    }

    #[test]
    fn a_tree_that_changes_while_staging_is_not_published() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let racing = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let racing_in_loader = racing.clone();
        let loader: Arc<dyn PluginLoader> = Arc::new(FnPluginLoader::new(
            move |plugin_id: &str, directory: &Path| -> Result<PluginRegistration, String> {
                let registration = load_plugin(plugin_id, directory)?;
                if racing_in_loader.load(Ordering::SeqCst) {
                    std::fs::write(directory.join(EXTERNAL_MANIFEST_FILE), "v2").unwrap();
                }
                Ok(registration)
            },
        ));
        let reloader = PluginReloader::new(root.path(), loader);
        reloader.reload("acme.status").unwrap();
        let previous = reloader.layer("acme.status").unwrap();

        racing.store(true, Ordering::SeqCst);
        // The tree must differ from the live layer, otherwise the reload
        // short-circuits as unchanged and the loader (where the race is
        // injected) never runs.
        write_plugin(root.path(), "acme.status", "v1-racing");
        let error = reloader.reload("acme.status").unwrap_err();

        assert!(matches!(
            error,
            ReloadError::Source { plugin, .. } if plugin == "acme.status"
        ));
        assert!(
            Arc::ptr_eq(&previous, &reloader.layer("acme.status").unwrap()),
            "a tree that moved during staging must not be published"
        );
    }

    #[test]
    fn reload_all_reports_mixed_outcomes() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "alpha.plugin", "v1");
        write_plugin(root.path(), "beta.plugin", "v1");
        write_plugin(root.path(), "broken.plugin", "broken");
        let reloader = PluginReloader::new(root.path(), loader());

        let first = reloader.reload_all();
        assert_eq!(
            first["alpha.plugin"].as_ref().unwrap(),
            &ReloadOutcome::Added
        );
        assert_eq!(
            first["beta.plugin"].as_ref().unwrap(),
            &ReloadOutcome::Added
        );
        assert!(matches!(
            first["broken.plugin"].as_ref().unwrap_err(),
            ReloadError::Registration { .. }
        ));

        write_plugin(root.path(), "alpha.plugin", "v2");
        let second = reloader.reload_all();
        assert!(matches!(
            second["alpha.plugin"].as_ref().unwrap(),
            ReloadOutcome::Replaced { .. }
        ));
        assert_eq!(
            second["beta.plugin"].as_ref().unwrap(),
            &ReloadOutcome::Unchanged
        );
        assert!(matches!(
            second["broken.plugin"].as_ref().unwrap_err(),
            ReloadError::Registration { .. }
        ));
    }

    #[test]
    fn dependencies_reload_before_dependents() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.consumer", "v1");
        write_plugin(root.path(), "acme.provider", "v1");
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let dependencies = BTreeMap::from([(
            "acme.consumer".to_string(),
            vec!["acme.provider".to_string()],
        )]);
        let reloader = PluginReloader::new(
            root.path(),
            recording_loader(recorded.clone(), dependencies),
        );

        // Both plugins must have a live layer so the reloader can read the
        // dependency from their manifests.
        reloader.reload("acme.consumer").unwrap();
        reloader.reload("acme.provider").unwrap();
        recorded.lock().unwrap().clear();

        write_plugin(root.path(), "acme.consumer", "v2");
        write_plugin(root.path(), "acme.provider", "v2");
        let outcomes = reloader.reload_all();

        assert_eq!(outcomes.len(), 2);
        assert!(outcomes.values().all(Result::is_ok));
        assert_eq!(
            recorded.lock().unwrap().clone(),
            vec!["acme.provider".to_string(), "acme.consumer".to_string()],
            "a dependency must be reloaded before its dependent"
        );
    }

    #[test]
    fn a_cycle_still_reloads_every_plugin() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.a", "v1");
        write_plugin(root.path(), "acme.b", "v1");
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let dependencies = BTreeMap::from([
            ("acme.a".to_string(), vec!["acme.b".to_string()]),
            ("acme.b".to_string(), vec!["acme.a".to_string()]),
        ]);
        let reloader = PluginReloader::new(root.path(), recording_loader(recorded, dependencies));
        reloader.reload("acme.a").unwrap();
        reloader.reload("acme.b").unwrap();

        write_plugin(root.path(), "acme.a", "v2");
        write_plugin(root.path(), "acme.b", "v2");

        assert_eq!(
            reloader.reload_order().unwrap_err(),
            OrderError::Cycle("acme.a".to_string())
        );
        let outcomes = reloader.reload_all();
        assert_eq!(outcomes.len(), 2);
        for id in ["acme.a", "acme.b"] {
            assert!(
                matches!(outcomes[id], Ok(ReloadOutcome::Replaced { .. })),
                "`{id}` must still be reloaded despite the cycle"
            );
        }
    }

    #[test]
    fn a_failing_dependency_does_not_stop_its_dependents() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.consumer", "v1");
        write_plugin(root.path(), "acme.provider", "v1");
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let dependencies = BTreeMap::from([(
            "acme.consumer".to_string(),
            vec!["acme.provider".to_string()],
        )]);
        let reloader = PluginReloader::new(
            root.path(),
            recording_loader(recorded.clone(), dependencies),
        );

        // Both plugins must have a live layer so the reloader can read the
        // dependency from the consumer's manifest.
        reloader.reload("acme.consumer").unwrap();
        reloader.reload("acme.provider").unwrap();

        // The provider breaks while the consumer changes: both are due, and
        // the provider is visited first because the consumer depends on it.
        write_plugin(root.path(), "acme.provider", "broken");
        write_plugin(root.path(), "acme.consumer", "v2");
        let outcomes = reloader.reload_all();

        assert_eq!(outcomes.len(), 2);
        assert!(
            matches!(
                outcomes["acme.provider"],
                Err(ReloadError::Registration { .. })
            ),
            "the broken provider must report its own failure"
        );
        assert!(
            matches!(
                outcomes["acme.consumer"],
                Ok(ReloadOutcome::Replaced { .. })
            ),
            "a dependent must still get its own outcome after a dependency fails"
        );
    }

    #[test]
    fn the_fingerprint_is_deterministic_and_content_addressed() {
        let first = tempdir().unwrap();
        let second = tempdir().unwrap();
        for root in [first.path(), second.path()] {
            std::fs::create_dir_all(root.join("nested")).unwrap();
        }
        std::fs::write(first.path().join("a.txt"), "one").unwrap();
        std::fs::write(first.path().join("nested/b.txt"), "two").unwrap();
        // Same content, written in the opposite order.
        std::fs::write(second.path().join("nested/b.txt"), "two").unwrap();
        std::fs::write(second.path().join("a.txt"), "one").unwrap();

        let fingerprint = fingerprint_plugin_tree(first.path()).unwrap();
        assert_eq!(fingerprint, fingerprint_plugin_tree(first.path()).unwrap());
        assert_eq!(fingerprint, fingerprint_plugin_tree(second.path()).unwrap());

        std::fs::write(first.path().join("a.txt"), "changed").unwrap();
        let changed = fingerprint_plugin_tree(first.path()).unwrap();
        assert_ne!(fingerprint, changed);

        std::fs::remove_file(first.path().join("a.txt")).unwrap();
        std::fs::write(first.path().join("renamed.txt"), "changed").unwrap();
        assert_ne!(
            changed,
            fingerprint_plugin_tree(first.path()).unwrap(),
            "a path is part of the fingerprint"
        );
    }

    #[tokio::test]
    async fn an_old_layer_arc_stays_usable_after_replacement() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let reloader = PluginReloader::new(root.path(), loader());
        reloader.reload("acme.status").unwrap();
        let old = reloader.layer("acme.status").unwrap();

        write_plugin(root.path(), "acme.status", "v2");
        reloader.reload("acme.status").unwrap();

        assert_eq!(old.tools()[0].execute(&json!({})).await.content, "v1");
        assert_eq!(
            reloader.layer("acme.status").unwrap().tools()[0]
                .execute(&json!({}))
                .await
                .content,
            "v2"
        );
        assert_eq!(
            reloader
                .layer_by_name(old.layer_name())
                .unwrap()
                .fingerprint(),
            old.fingerprint()
        );
    }

    #[test]
    fn path_like_plugin_ids_are_refused() {
        let root = tempdir().unwrap();
        let reloader = PluginReloader::new(root.path(), loader());
        for id in ["../escape", "folder/plugin", "folder\\plugin", "Bad Id", ""] {
            assert!(
                matches!(reloader.reload(id), Err(ReloadError::InvalidId(_))),
                "unsafe id should be refused: {id:?}"
            );
        }
        assert!(reloader.layer("").is_none());
    }

    #[test]
    fn a_registry_package_stages_its_declarative_tools() {
        let root = tempdir().unwrap();
        let package = root.path().join("acme.status");
        std::fs::create_dir_all(&package).unwrap();
        let manifest = PackageManifest {
            id: "acme.status".into(),
            version: "1.0.0".into(),
            api_version: crate::PLUGIN_API_VERSION,
            category: None,
            subcategory: None,
            description: "a test package".into(),
            dependencies: Vec::new(),
            capabilities: vec!["tool.test_tool".into()],
            requested_permissions: vec!["tools.register".into()],
            tools: vec![DeclarativeTool {
                name: "test_tool".into(),
                description: "does nothing".into(),
                risk: "read_only".into(),
                input_schema: json!({"type": "object"}),
                kind: ToolKind::Http {
                    url: "https://example.invalid/status".into(),
                    method: None,
                    body: None,
                    headers: BTreeMap::new(),
                },
            }],
        };
        std::fs::write(
            package.join(PACKAGE_MANIFEST_FILE),
            serde_json::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        let reloader = PluginReloader::new(root.path(), Arc::new(PackagePluginLoader));

        assert_eq!(
            reloader.reload("acme.status").unwrap(),
            ReloadOutcome::Added
        );
        let layer = reloader.layer("acme.status").unwrap();
        assert_eq!(layer.tools().len(), 1);
        assert_eq!(layer.tools()[0].spec().name, "test_tool");
        assert!(matches!(
            reloader.reload_all()["acme.status"].as_ref().unwrap(),
            ReloadOutcome::Unchanged
        ));
    }

    #[test]
    fn the_reloader_is_shareable_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<PluginReloader>();
        assert_send_sync::<PluginLayer>();
    }
}
