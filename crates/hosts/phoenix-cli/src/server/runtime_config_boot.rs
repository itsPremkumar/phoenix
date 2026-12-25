//! Serve-side boot wiring for the runtime configuration.
//!
//! This module owns the process-lifetime pieces of the runtime-config
//! integration: the boot snapshot, the single-writer coordinator, the reader
//! handle and the debounced file watcher. It is declared as
//! `pub mod runtime_config_boot;` from `server/mod.rs` and started by
//! `serve.rs` once the store repositories are open.
//!
//! Serve wiring, at the startup point where the store repositories have
//! opened and the configuration directory is resolvable:
//!
//! ```ignore
//! let config_base = phoenix_config::Config::discover_path()
//!     .ok()
//!     .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
//!     .unwrap_or_else(|| std::path::PathBuf::from("."));
//! let runtime_config_boot =
//!     super::runtime_config_boot::RuntimeConfigBoot::start(config.clone(), &config_base).await?;
//! // ... on shutdown, after `supervise` returns and before `cancellation.cancel()`:
//! runtime_config_boot.shutdown().await;
//! ```
//!
//! Nothing here opens a database or touches the store; the persisted admin
//! layer is loaded by `serve.rs` after the repositories open (architecture
//! §2.2 step 4).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use phoenix_api::RuntimeConfigReload;
use phoenix_config::model_config::{
    signature, FileMeta, ModelConfig, ModelConfigHandle, Signature,
};
use phoenix_config::runtime_config::{
    catalog_covers_legacy, reload_from_targets_with_source, spawn_watcher_with_baseline,
    ConfigCoordinator, ConfigLayers, ReloadOutcome, ReloadSource, RuntimeConfig,
    RuntimeConfigHandle, RuntimeWatchHandle, Section, SectionError, WatchParams, WatchTargets,
};
use phoenix_config::Config;
use tokio_util::sync::CancellationToken;

/// How long [`RuntimeConfigBoot::shutdown`] waits for the watcher thread
/// before logging and returning. The watcher checks cancellation every poll
/// (250 ms by default), so this is comfortably above one poll interval.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Editable model catalog file, relative to the configuration directory.
pub(crate) const MODELS_FILE: &str = "models.toml";
/// Editable provider definitions file, relative to the configuration
/// directory.
pub(crate) const PROVIDERS_FILE: &str = "providers.toml";
/// Operator selections file, relative to the configuration directory.
pub(crate) const OPERATOR_FILE: &str = "operator.toml";
/// Optional plugin enablement overlay (`[plugins.<id>] enabled = ...`).
pub(crate) const PLUGIN_ENABLEMENT_FILE: &str = "plugins.toml";

/// Why [`RuntimeConfigBoot::start_with_model_config`] failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RuntimeConfigBootError {
    /// Fatal: the boot snapshot does not pass whole-candidate validation.
    CoordinatorInvalidBoot { failures: Vec<SectionError> },
    /// Fatal: startup could not resolve runtime configuration files on the
    /// blocking pool.
    TargetDiscoveryFailed { reason: String },
    /// Non-fatal when raised through [`RuntimeConfigBoot::start_with_model_config`]: the
    /// watcher could not be started, so the boot snapshot keeps serving with
    /// no live reloads.
    WatcherUnavailable { reason: String },
}

impl RuntimeConfigBootError {
    /// Whether this failure aborts serve startup.
    pub(crate) fn is_fatal(&self) -> bool {
        matches!(
            self,
            Self::CoordinatorInvalidBoot { .. } | Self::TargetDiscoveryFailed { .. }
        )
    }
}

impl std::fmt::Display for RuntimeConfigBootError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CoordinatorInvalidBoot { failures } => {
                f.write_str("boot runtime configuration is invalid: ")?;
                for (index, failure) in failures.iter().enumerate() {
                    if index > 0 {
                        f.write_str("; ")?;
                    }
                    write!(f, "{failure}")?;
                }
                Ok(())
            }
            Self::TargetDiscoveryFailed { reason } => {
                write!(f, "runtime config target discovery failed: {reason}")
            }
            Self::WatcherUnavailable { reason } => {
                write!(f, "runtime config watcher unavailable: {reason}")
            }
        }
    }
}

impl std::error::Error for RuntimeConfigBootError {}

/// The running runtime-configuration writers for one serve process.
///
/// Dropping the value still stops the watcher (the committed
/// [`RuntimeWatchHandle`] cancels and joins on drop), but
/// [`RuntimeConfigBoot::shutdown`] is explicit so the join is bounded and a
/// timeout is logged.
pub(crate) struct RuntimeConfigBoot {
    handle: RuntimeConfigHandle,
    shutdown: CancellationToken,
    /// `None` when the watch targets were unavailable at boot: the boot
    /// snapshot keeps serving and the process continues (non-fatal).
    watcher: Option<RuntimeWatchHandle>,
    /// The watched files and boot layers, kept so an admin-triggered reload
    /// re-reads exactly what the watcher polls through the same precedence
    /// chain. The watcher owns its own clones.
    targets: WatchTargets,
    layers: ConfigLayers,
}

impl std::fmt::Debug for RuntimeConfigBoot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RuntimeConfigBoot")
            .field("watcher_attached", &self.watcher.is_some())
            .finish_non_exhaustive()
    }
}

impl RuntimeConfigBoot {
    /// Build the boot snapshot, the coordinator and the watcher.
    ///
    /// A boot snapshot that fails validation is fatal
    /// ([`RuntimeConfigBootError::CoordinatorInvalidBoot`]). A watcher that
    /// cannot be started is not: the boot handle is returned without a
    /// watcher and a warning is emitted
    /// ([`RuntimeConfigBootError::WatcherUnavailable`]).
    #[cfg(test)]
    pub(crate) async fn start(
        config: impl Into<Arc<Config>>,
        base: &Path,
    ) -> Result<RuntimeConfigBoot, RuntimeConfigBootError> {
        Self::start_with_model_config(config, None, base).await
    }

    /// Build the boot snapshot, coordinator, and watcher reusing the already-loaded model configuration.
    ///
    /// `serve.rs` loads the editable model configuration before this boot
    /// runs. When that snapshot was applied, its validated catalog is the boot
    /// catalog (no second parse, resolve or catalog validation) and the file
    /// watcher starts from the snapshot's own metadata signature, so startup
    /// does not re-apply files that are already live. An unavailable or
    /// rejected snapshot falls back to the historical [`RuntimeConfig::from_boot`]
    /// + full validation path.
    pub(crate) async fn start_with_model_config(
        config: impl Into<Arc<Config>>,
        model_config: Option<&ModelConfigHandle>,
        base: &Path,
    ) -> Result<RuntimeConfigBoot, RuntimeConfigBootError> {
        let config = config.into();
        let target_config = Arc::clone(&config);
        let base = base.to_path_buf();
        let targets = tokio::task::spawn_blocking(move || watch_targets(&target_config, &base))
            .await
            .map_err(|error| RuntimeConfigBootError::TargetDiscoveryFailed {
                reason: error.to_string(),
            })?;
        let snapshot = model_config.and_then(applied_snapshot);
        Self::start_with_shared_config(config, snapshot, targets).await
    }

    /// Test helper: start with explicit targets.
    ///
    /// The file targets are injected so tests can watch a tempdir without
    /// touching the operator's real `operator.toml` (read-only to tooling).
    #[cfg(test)]
    async fn start_with_targets(
        config: impl Into<Arc<Config>>,
        targets: WatchTargets,
    ) -> Result<RuntimeConfigBoot, RuntimeConfigBootError> {
        Self::start_with_shared_config(config.into(), None, targets).await
    }

    /// Test helper: start with explicit targets and an applied model-config snapshot.
    #[cfg(test)]
    async fn start_with_model_config_and_targets(
        config: impl Into<Arc<Config>>,
        model_config: &ModelConfigHandle,
        targets: WatchTargets,
    ) -> Result<RuntimeConfigBoot, RuntimeConfigBootError> {
        Self::start_with_shared_config(config.into(), applied_snapshot(model_config), targets).await
    }

    async fn start_with_shared_config(
        config: Arc<Config>,
        model_config: Option<ModelConfig>,
        targets: WatchTargets,
    ) -> Result<RuntimeConfigBoot, RuntimeConfigBootError> {
        let layers = boot_layers(&config);
        // Availability is decided on the injected targets, exactly as before:
        // a caller-provided absent set is not second-guessed into the
        // locator's real files. Resolution only repairs what is actually
        // watched.
        let resolved_targets = targets.resolved();
        let base = resolved_targets
            .models
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        // Reuse the loader's catalog only when it answers for every model the
        // legacy tables name; a hand-written `[[models]]` entry (or the
        // `default-chat` placeholder) would otherwise vanish from boot.
        let catalog = model_config
            .as_ref()
            .map(|snapshot| Arc::clone(&snapshot.catalog))
            .filter(|catalog| catalog_covers_legacy(catalog, &config));
        let reused_catalog = catalog.is_some();
        let boot = RuntimeConfig::from_boot_with_catalog(&config, catalog);
        // The model-config loader already ran the typed catalog gate over
        // exactly these entries; only the sections it does not own are left.
        let failures = if reused_catalog {
            boot.validate_selections()
        } else {
            boot.validate()
        };
        if !failures.is_empty() {
            return Err(RuntimeConfigBootError::CoordinatorInvalidBoot { failures });
        }

        let coordinator = Arc::new(ConfigCoordinator::new(boot));
        let handle = RuntimeConfigHandle::new(Arc::clone(&coordinator)).with_legacy_config(config);
        let shutdown = CancellationToken::new();
        // The admin reload hook re-reads the same resolved targets the
        // watcher polls: unresolved paths would make it fail in exactly the
        // deployments the watcher repairs through the model-config locator.
        let reload_targets = resolved_targets.clone();
        // Seed the watcher with the signature of the files the boot snapshot
        // was built from: unchanged files are not parsed and validated a
        // second time at startup. A changed file no longer matches this
        // signature, so its reload still fires.
        let baseline = model_config
            .as_ref()
            .and_then(|snapshot| seeded_signature(&resolved_targets, snapshot));

        let watcher = match unavailable_targets(&targets) {
            Some(reason) => {
                let error = RuntimeConfigBootError::WatcherUnavailable { reason };
                debug_assert!(
                    !error.is_fatal(),
                    "watcher availability must never abort serve startup"
                );
                tracing::warn!(
                    event = "config.watch.unavailable",
                    base = %base.display(),
                    error = %error,
                    "runtime config watch targets are unavailable; keeping the boot snapshot"
                );
                None
            }
            None => Some(spawn_watcher_with_baseline(
                resolved_targets,
                layers.clone(),
                Arc::clone(&coordinator),
                shutdown.clone(),
                WatchParams::default(),
                baseline,
            )),
        };

        Ok(Self {
            handle,
            shutdown,
            watcher,
            targets: reload_targets,
            layers,
        })
    }

    /// The reader handle shared with every snapshot consumer.
    pub(crate) fn handle(&self) -> &RuntimeConfigHandle {
        &self.handle
    }

    /// The admin-API reload hook backed by this boot's watched targets and
    /// coordinator.
    ///
    /// It re-reads exactly what the file watcher polls (through the same
    /// shared read-validate-swap body) and attributes the publish to the admin
    /// API, so the route can never apply a snapshot the watcher would not
    /// have produced.
    pub(crate) fn admin_reload_hook(&self) -> Arc<dyn RuntimeConfigReload> {
        Arc::new(AdminRuntimeConfigReload {
            targets: self.targets.clone(),
            layers: self.layers.clone(),
            coordinator: Arc::clone(self.handle.coordinator()),
        })
    }

    /// Whether the file watcher is running (`false` on the non-fatal
    /// watcher-unavailable path).
    #[cfg(test)]
    pub(crate) fn watcher_running(&self) -> bool {
        self.watcher.is_some()
    }

    /// Cancel and join the watcher, bounded by [`SHUTDOWN_TIMEOUT`].
    pub(crate) async fn shutdown(mut self) {
        self.shutdown.cancel();
        let Some(watcher) = self.watcher.take() else {
            return;
        };
        watcher.cancel();
        // The committed watcher joins its thread in `Drop`; run that drop on
        // the blocking pool so a poll or backoff sleep cannot stall the async
        // shutdown path, and bound how long we wait for it.
        let join = tokio::task::spawn_blocking(move || drop(watcher));
        match tokio::time::timeout(SHUTDOWN_TIMEOUT, join).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(
                event = "config.watch.shutdown_failed",
                %error,
                "runtime config watcher task failed while joining"
            ),
            Err(_) => tracing::warn!(
                event = "config.watch.shutdown_timeout",
                timeout_ms = SHUTDOWN_TIMEOUT.as_millis() as u64,
                "runtime config watcher did not stop in time; it exits at its next poll"
            ),
        }
    }
}

/// Applies an admin-triggered reload through the boot coordinator.
///
/// Holds clones, not the [`RuntimeConfigBoot`] itself: the hook is installed in
/// the API `Extras` and outlives the boot value's move into shutdown.
struct AdminRuntimeConfigReload {
    targets: WatchTargets,
    layers: ConfigLayers,
    coordinator: Arc<ConfigCoordinator>,
}

#[async_trait::async_trait]
impl RuntimeConfigReload for AdminRuntimeConfigReload {
    async fn reload(&self) -> Result<u64, Vec<SectionError>> {
        let targets = self.targets.clone();
        let layers = self.layers.clone();
        let coordinator = Arc::clone(&self.coordinator);
        // Reading, parsing and validating the files is blocking work; keep it
        // off the async workers, exactly like the watcher thread does.
        let outcome = tokio::task::spawn_blocking(move || {
            reload_from_targets_with_source(&targets, &layers, &coordinator, ReloadSource::AdminApi)
        })
        .await;
        match outcome {
            Ok(ReloadOutcome::Applied { version }) => Ok(version),
            Ok(ReloadOutcome::Rejected { failures, .. }) => Err(failures
                .into_iter()
                .map(|failure| SectionError {
                    section: failure.section,
                    reason: failure.reason,
                })
                .collect()),
            Ok(ReloadOutcome::Unavailable { errors, .. }) => Err(errors
                .into_iter()
                .map(|error| SectionError {
                    section: error.section,
                    reason: error.to_string(),
                })
                .collect()),
            // The blocking task only fails if it panicked or the runtime is
            // shutting down; the section is a carrier for the reason because
            // no candidate was validated.
            Err(join_error) => Err(vec![SectionError {
                section: Section::WorkspaceSettings,
                reason: format!("the runtime-config reload task failed: {join_error}"),
            }]),
        }
    }
}

/// Derive the watched files from the real configuration layout.
///
/// `base` is the configuration directory (`phoenix.toml`'s parent, the same
/// base `store::StoreServer::from_config` resolves relative paths against),
/// and it owns the model catalog, provider definitions and plugin overlay.
/// Operator selections do not live there: [`operator_config_path`] follows
/// the model-config locator to the operator home. The plugin overlay is
/// optional and watched only when it exists: `read_target_layers` reports a
/// missing target as an I/O failure, which would keep every reload in
/// backoff.
pub(crate) fn watch_targets(config: &Config, base: &Path) -> WatchTargets {
    let plugin_overlay = base.join(PLUGIN_ENABLEMENT_FILE);
    let plugin_enablement = if plugin_overlay.is_file() {
        Some(plugin_overlay)
    } else {
        if !config.plugins.is_empty() {
            tracing::debug!(
                path = %plugin_overlay.display(),
                "plugin enablement overlay is absent; the boot [plugins] table stays authoritative"
            );
        }
        None
    };

    WatchTargets {
        models: base.join(MODELS_FILE),
        providers: base.join(PROVIDERS_FILE),
        operator: operator_config_path(base),
        plugin_enablement,
    }
}

/// The live operator selections file.
///
/// The model-config locator is the single source of truth for this path
/// (`server::service::config_environment` exports its result as
/// `PHOENIX_OPERATOR_CONFIG_FILE` to the serve child): the environment
/// override wins, then `.phoenix/` in the cwd ancestors, then the Phoenix
/// home. `base` is only the last resort when no home can be derived; the
/// operator file never lives under the configuration directory on its own.
fn operator_config_path(base: &Path) -> PathBuf {
    phoenix_config::model_config::discover()
        .map(|sources| sources.operator)
        .unwrap_or_else(|_| {
            phoenix_config::model_config::phoenix_home_dir()
                .unwrap_or_else(|| base.to_path_buf())
                .join(OPERATOR_FILE)
        })
}

/// The workspace layer that is not carried by the watched files.
///
/// A reload re-resolves every layer, so the boot `phoenix.toml` values
/// (workspace default model, plugin composition, toolsets and the `[plugins]`
/// table) must be seeded here or the first file reload would drop them from
/// the snapshot. The environment layer is re-read by the watcher on every
/// reload and is intentionally not seeded.
fn boot_layers(config: &Config) -> ConfigLayers {
    let mut layers = ConfigLayers::default();
    layers.workspace.workspace.default_model = config
        .default_model_id()
        .map(str::to_owned)
        .or_else(|| config.default_model.clone());
    layers.workspace.workspace.plugin_composition = Some(config.plugin_composition.clone());
    layers.workspace.workspace.toolsets = config.toolsets.clone();
    layers.workspace.plugins = config.plugins.clone();
    layers
}

/// The applied loader snapshot, if any.
///
/// A rejected or absent configuration keeps the boot snapshot serving: its
/// handle may still hold an empty placeholder, which must never replace the
/// legacy catalog.
fn applied_snapshot(model_config: &ModelConfigHandle) -> Option<ModelConfig> {
    model_config
        .status()
        .is_applied()
        .then(|| model_config.snapshot())
}

/// The metadata signature of the watched files as the loader observed them.
///
/// Returns `None` when the snapshot's provenance does not cover every watched
/// path: the watcher then starts empty (the historical behavior) instead of
/// guessing a baseline that could hide a real change.
fn seeded_signature(targets: &WatchTargets, snapshot: &ModelConfig) -> Option<Signature> {
    let mut baseline = Signature::new();
    for path in [&targets.models, &targets.providers, &targets.operator] {
        let stamp = snapshot.provenance.provenance.get(path)?;
        baseline.insert(
            path.clone(),
            Some(FileMeta {
                len: stamp.len,
                mtime_ms: stamp.mtime_ms,
            }),
        );
    }
    if let Some(plugin) = &targets.plugin_enablement {
        baseline.extend(signature(std::slice::from_ref(plugin)));
    }
    Some(baseline)
}

/// Why the watcher cannot be started, or `None` when at least one target is
/// readable. Individual missing files are handled by the watcher's backoff;
/// watching nothing at all would only spin, so that case keeps the boot
/// snapshot with a warning instead.
fn unavailable_targets(targets: &WatchTargets) -> Option<String> {
    if targets.paths().iter().any(|path| path.is_file()) {
        return None;
    }
    Some(format!(
        "none of the runtime config targets exist under the configuration directory ({})",
        targets
            .models
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .display()
    ))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use phoenix_config::model_config::{load_from, ModelConfigHandle, SourceSet};

    use super::*;

    const MODELS: &str = r#"
schema_version = 1

[aliases]
a = "p/m"
b = "p/m"

[[models]]
canonical_id = "p/m"
provider = "p"
upstream_name = "m"
display_name = "M"
context_window = 1
max_output_tokens = 1

[models.cost_per_million]
input = 0.0
output = 0.0
"#;

    const PROVIDERS: &str = r#"
schema_version = 1

[[providers]]
id = "p"
base_url = "https://example.invalid/v1"
"#;

    fn operator(default_model: &str) -> String {
        format!(
            r#"
schema_version = 1
profile = "default"

[defaults]
default_provider = "p"

[profiles.default]
default_model = "{default_model}"
"#
        )
    }

    fn seed(dir: &Path) {
        std::fs::create_dir_all(dir).expect("create temp dir");
        std::fs::write(dir.join(MODELS_FILE), MODELS).expect("write models");
        std::fs::write(dir.join(PROVIDERS_FILE), PROVIDERS).expect("write providers");
        std::fs::write(dir.join(OPERATOR_FILE), operator("p/m")).expect("write operator");
    }

    /// Explicit targets for the injected-target tests: every file, including
    /// the operator file, lives in the tempdir so the real operator home is
    /// never read or written.
    fn seed_targets(dir: &Path) -> WatchTargets {
        seed(dir);
        WatchTargets {
            models: dir.join(MODELS_FILE),
            providers: dir.join(PROVIDERS_FILE),
            operator: dir.join(OPERATOR_FILE),
            plugin_enablement: None,
        }
    }

    /// A boot configuration matching [`seed_targets`]: one resolvable model
    /// `p/m` on provider `p` with `p/m` as the default.
    ///
    /// [`RuntimeConfigBoot::start`] rejects a boot snapshot that fails
    /// whole-candidate validation (the default `Config` has no provider and no
    /// default model), and the reload candidate must resolve the boot
    /// workspace default model, so the fixture and the seeded files agree.
    fn valid_boot_config() -> Config {
        let mut config = Config::default();
        config.providers.push(phoenix_config::ProviderConfig {
            id: "p".into(),
            base_url: "https://example.invalid/v1".into(),
            ..phoenix_config::ProviderConfig::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "p/m".into(),
            provider: "p".into(),
            model: "m".into(),
            display_name: "M".into(),
            ..phoenix_config::ModelConfig::default()
        });
        config.default_model = Some("p/m".into());
        config
    }

    fn wait_for_version(handle: &RuntimeConfigHandle, version: u64, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if handle.version() >= version {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        handle.version() >= version
    }

    /// The model-config handle over the same tempdir targets: the boot path
    /// receives what `serve.rs` receives from `load_handle()`.
    fn model_config_handle(targets: &WatchTargets) -> ModelConfigHandle {
        let sources = SourceSet {
            models: targets.models.clone(),
            providers: targets.providers.clone(),
            operator: targets.operator.clone(),
            provenance: std::collections::BTreeMap::new(),
        };
        ModelConfigHandle::new(load_from(&sources, 1).expect("test model config loads"))
    }

    #[test]
    fn watch_targets_keep_models_providers_and_plugins_on_base() {
        let temp = tempfile::tempdir().expect("temp dir");
        seed(temp.path());
        std::fs::write(
            temp.path().join(PLUGIN_ENABLEMENT_FILE),
            "[plugins.alpha]\nenabled = true\n",
        )
        .expect("write plugin overlay");

        let targets = watch_targets(&Config::default(), temp.path());

        assert_eq!(targets.models, temp.path().join(MODELS_FILE));
        assert_eq!(targets.providers, temp.path().join(PROVIDERS_FILE));
        assert_eq!(
            targets.plugin_enablement.as_deref(),
            Some(temp.path().join(PLUGIN_ENABLEMENT_FILE).as_path())
        );
    }

    #[test]
    fn operator_target_follows_the_operator_home_not_base() {
        let temp = tempfile::tempdir().expect("temp dir");
        let base = temp.path();

        let targets = watch_targets(&Config::default(), base);

        assert_eq!(
            targets.operator.file_name(),
            Some(std::ffi::OsStr::new(OPERATOR_FILE))
        );
        assert!(
            !targets.operator.starts_with(base),
            "operator.toml lives in the operator home, never under the configuration directory: {}",
            targets.operator.display()
        );
        if let Some(explicit) = std::env::var_os(phoenix_config::model_config::ENV_OPERATOR) {
            assert_eq!(
                targets.operator,
                PathBuf::from(explicit),
                "the launcher's PHOENIX_OPERATOR_CONFIG_FILE override must win"
            );
        }
    }

    #[test]
    fn watch_targets_skip_a_missing_plugin_overlay() {
        let temp = tempfile::tempdir().expect("temp dir");
        seed(temp.path());
        let mut config = Config::default();
        config.plugins.insert("alpha".into(), Default::default());

        let targets = watch_targets(&config, temp.path());

        assert!(
            targets.plugin_enablement.is_none(),
            "a missing overlay must not be watched: it would stall every reload in backoff"
        );
    }

    #[test]
    fn boot_layers_carry_the_workspace_and_plugin_tables() {
        let mut config = Config {
            default_model: Some("p/m".into()),
            ..Config::default()
        };
        config.plugins.insert("alpha".into(), Default::default());

        let layers = boot_layers(&config);

        assert_eq!(
            layers.workspace.workspace.default_model.as_deref(),
            Some("p/m")
        );
        assert!(layers.workspace.plugins.contains_key("alpha"));
        assert_eq!(
            layers.workspace.workspace.plugin_composition,
            Some(config.plugin_composition.clone())
        );
    }

    #[tokio::test]
    async fn start_applies_a_file_change_after_the_debounce() {
        let temp = tempfile::tempdir().expect("temp dir");
        let boot =
            RuntimeConfigBoot::start_with_targets(valid_boot_config(), seed_targets(temp.path()))
                .await
                .expect("boot wiring");
        assert!(boot.watcher_running(), "seeded targets start the watcher");
        assert!(
            wait_for_version(boot.handle(), 1, Duration::from_secs(5)),
            "the watcher must apply the initial files"
        );

        std::fs::write(temp.path().join(OPERATOR_FILE), operator("b")).expect("change operator");
        assert!(
            wait_for_version(boot.handle(), 2, Duration::from_secs(5)),
            "a stable change must be applied after the debounce"
        );
        assert_eq!(boot.handle().current().operator.default_model(), Some("b"));
        boot.shutdown().await;
    }

    #[tokio::test]
    async fn shutdown_stops_the_watcher() {
        let temp = tempfile::tempdir().expect("temp dir");
        let boot =
            RuntimeConfigBoot::start_with_targets(valid_boot_config(), seed_targets(temp.path()))
                .await
                .expect("boot wiring");
        let handle = boot.handle().clone();
        assert!(wait_for_version(&handle, 1, Duration::from_secs(5)));
        boot.shutdown().await;

        let settled = handle.version();
        std::fs::write(temp.path().join(OPERATOR_FILE), operator("b")).expect("change operator");
        std::thread::sleep(Duration::from_millis(1_000));
        assert_eq!(
            handle.version(),
            settled,
            "a stopped watcher must not publish after shutdown"
        );
    }

    #[tokio::test]
    async fn missing_targets_are_non_fatal() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = WatchTargets {
            models: temp.path().join(MODELS_FILE),
            providers: temp.path().join(PROVIDERS_FILE),
            operator: temp.path().join(OPERATOR_FILE),
            plugin_enablement: None,
        };
        let boot = RuntimeConfigBoot::start_with_targets(valid_boot_config(), targets)
            .await
            .expect("watcher unavailability is non-fatal");
        assert!(!boot.watcher_running());
        assert_eq!(boot.handle().version(), 0);
        boot.shutdown().await;
    }

    #[tokio::test]
    async fn admin_reload_hook_applies_targets_through_the_coordinator() {
        let temp = tempfile::tempdir().expect("temp dir");
        let boot =
            RuntimeConfigBoot::start_with_targets(valid_boot_config(), seed_targets(temp.path()))
                .await
                .expect("boot wiring");
        assert!(boot.watcher_running());
        assert!(
            wait_for_version(boot.handle(), 1, Duration::from_secs(5)),
            "the watcher applies the seeded files first"
        );
        let hook = boot.admin_reload_hook();

        // The same unchanged files still apply: the admin path is a writer,
        // not a change detector.
        let version = hook.reload().await.expect("valid target files apply");
        assert_eq!(version, 2);
        assert_eq!(boot.handle().version(), version);
        assert_eq!(
            boot.handle().current().operator.default_model(),
            Some("p/m")
        );

        std::fs::write(temp.path().join(MODELS_FILE), "schema_version = [broken")
            .expect("corrupt models");
        let errors = hook
            .reload()
            .await
            .expect_err("malformed target is rejected");
        assert!(
            errors
                .iter()
                .any(|error| error.section == Section::ModelCatalog),
            "{errors:?}"
        );
        assert_eq!(
            boot.handle().version(),
            version,
            "a rejection keeps the previous snapshot"
        );

        boot.shutdown().await;
    }

    #[tokio::test]
    async fn start_reuses_the_validated_model_config_snapshot() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed_targets(temp.path());
        let handle = model_config_handle(&targets);
        let catalog = handle.snapshot().catalog;

        let boot = RuntimeConfigBoot::start_with_model_config_and_targets(
            Config::default(),
            &handle,
            targets,
        )
        .await
        .expect("boot wiring");

        assert!(
            Arc::ptr_eq(&boot.handle().current().model_catalog.catalog, &catalog),
            "the boot snapshot must reuse the loader's validated catalog"
        );
        boot.shutdown().await;
    }

    #[tokio::test]
    async fn the_watcher_does_not_reapply_unchanged_files_at_startup() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed_targets(temp.path());
        let handle = model_config_handle(&targets);
        let boot = RuntimeConfigBoot::start_with_model_config_and_targets(
            Config::default(),
            &handle,
            targets,
        )
        .await
        .expect("boot wiring");
        assert!(boot.watcher_running());

        // Longer than the poll interval plus the debounce: the old watcher
        // applied the unchanged files within that window.
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        assert_eq!(
            boot.handle().version(),
            0,
            "files already in the boot snapshot must not trigger a startup reload"
        );

        std::fs::write(temp.path().join(OPERATOR_FILE), operator("b")).expect("change operator");
        assert!(
            wait_for_version(boot.handle(), 1, Duration::from_secs(5)),
            "a real edit must still be applied"
        );
        boot.shutdown().await;
    }

    #[tokio::test]
    async fn an_invalid_workspace_selection_still_aborts_the_model_config_path() {
        let temp = tempfile::tempdir().expect("temp dir");
        let targets = seed_targets(temp.path());
        let handle = model_config_handle(&targets);
        let config = Config {
            default_model: Some("missing/model".into()),
            ..Config::default()
        };

        let error =
            RuntimeConfigBoot::start_with_model_config_and_targets(config, &handle, targets)
                .await
                .expect_err("an invalid workspace selection must abort");

        assert!(matches!(
            error,
            RuntimeConfigBootError::CoordinatorInvalidBoot { .. }
        ));
    }

    #[tokio::test]
    async fn invalid_boot_is_fatal() {
        let temp = tempfile::tempdir().expect("temp dir");
        let config = Config {
            default_model: Some("missing/model".into()),
            ..Config::default()
        };

        let error = RuntimeConfigBoot::start(config, temp.path())
            .await
            .expect_err("an invalid boot snapshot must abort");

        assert!(error.is_fatal());
        assert!(matches!(
            error,
            RuntimeConfigBootError::CoordinatorInvalidBoot { .. }
        ));
    }

    /// Pins the wiring that the timing test above cannot prove on its own:
    /// the boot snapshot comes from the committed adapter, the coordinator is
    /// the single writer, and the handle is the committed reader.
    #[test]
    fn start_is_wired_to_the_committed_coordinator_and_watcher() {
        let source = include_str!("runtime_config_boot.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source precedes the tests");
        for needle in [
            "RuntimeConfig::from_boot",
            "ConfigCoordinator::new",
            "RuntimeConfigHandle::new",
            "spawn_watcher",
            "WatchParams::default",
            "self.shutdown.cancel()",
        ] {
            assert!(production.contains(needle), "missing wiring: {needle}");
        }
    }
}
