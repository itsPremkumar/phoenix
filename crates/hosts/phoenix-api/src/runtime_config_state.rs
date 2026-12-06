//! AppState compatibility adapter for runtime configuration (inert file).
//!
//! This module is the `(a) AppState - adapter before deletion` step of the
//! runtime-configuration integration architecture
//! (`docs/superpowers/specs/2026-12-06-runtime-config-integration-architecture.md`,
//! §2.1 and §4). It wraps `RuntimeConfigHandle` in the shape `AppState` will
//! expose and is deliberately **not** declared from `phoenix-api/src/lib.rs`
//! yet: an undeclared Rust module is inert, so this file cannot enter the
//! queued build or contaminate a gate (§3.2 of the architecture).
//!
//! ## Adapter phases (§4.2) and the deletion gate
//!
//! The boot configuration still owns 107 read mechanisms. Each section
//! migrates independently through `ConfigView`, and a section is deleted only
//! after its zero-dependents proof holds:
//!
//! 1. **Model catalog - 16 reads.** `ConfigView::models()`,
//!    `providers()`, `default_model()`; compatibility source
//!    `ModelSource::{Snapshot, Boot}`. Deletion gate:
//!    `rg 'state\.config\.(models|providers|default_model)' crates/hosts` is
//!    empty and V-04/V-05 pass.
//! 2. **Operator selections - 5 reads.** `ConfigView::operator()`; deletion
//!    gate: `rg 'config\.default_model_id\(\)|state\.config\.default_model'`
//!    matches only the adapter, V-06 passes.
//! 3. **Provider credentials - 5 reads.** `ConfigView::credentials()`;
//!    deletion gate: `rg '\.api_key\.expose\(\)' crates/hosts` is empty
//!    outside the provider boundary, V-07..V-09 pass.
//! 4. **Plugin catalog - 14 reads.** `ConfigView::plugins()`,
//!    `plugin_composition()`; deletion gate:
//!    `rg 'config\.plugins|config\.plugin_composition'` matches only the
//!    adapter, V-10/V-11 pass.
//! 5. **Workspace settings - 43 reads.** Split into `security()`,
//!    `limits()`, `observability()`, `tools()`, `server_config()`; deletion
//!    gate: the per-subsection `rg` is empty, V-13/V-14 pass.
//! 6. **Database - 17 reads.** `restart_bound_database()`; documented
//!    exception (`RestartBound`), never fed from a snapshot (RC-RB-03/04).
//! 7. **Feature flags - 7 reads.** `flag(name)`; deletion gate: per-flag
//!    `rg` is empty for runtime flags; compiled flags stay `RestartBound`.
//!
//! Counts: 16 + 5 + 5 + 14 + 43 + 17 + 7 = 107.
//!
//! Final deletion gate (§2.1 step 6, §4.3): every section has migrated, the
//! `boot_config` field is removed from `AppStateFields`, the process-wide slot
//! is deleted (`rg 'runtime_config_slot::current'` returns only the module
//! itself), and `RuntimeConfigAccess for AppState` returns the compatibility
//! field directly.
//!
//! ## Registration
//!
//! Registering this file needs G1 (`handle`/`view` declared in
//! `phoenix_config::runtime_config`) and G5 (`phoenix-api/src/lib.rs`
//! unfrozen). The gated wiring change is: add `phoenix-model-config` to
//! `phoenix-api/Cargo.toml`, declare `pub mod runtime_config_state;`, and
//! implement `RuntimeConfigAccess for AppState` behind the compatibility
//! field. Verification: `cargo test -p phoenix-api -j 1 runtime_config_state`.

use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use phoenix_config::runtime_config::handle::{RuntimeConfigHandle, VersionReceiver};
use phoenix_config::runtime_config::view::ConfigView;
use phoenix_config::Config;
use phoenix_model_config::resolve::ResolvedCatalog;

/// The handle was built without a boot `Config` attached.
///
/// This is not an error condition of the running server - `serve.rs` always
/// attaches the boot configuration - but tests and embedded consumers build a
/// handle from the coordinator alone. The adapter reports that explicitly
/// instead of panicking or inventing a boot value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyConfigUnavailable;

impl std::fmt::Display for LegacyConfigUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the runtime config handle has no boot Config attached")
    }
}

impl std::error::Error for LegacyConfigUnavailable {}

/// Adapter around [`RuntimeConfigHandle`] with the accessors routes will use
/// while sections migrate one at a time.
///
/// Reads are snapshot-first: the handle serves one immutable
/// `Arc<RuntimeConfig>`, and the boot `Config` is consulted only by the
/// `ConfigView` fallback arms that have not been deleted yet.
#[derive(Clone, Debug)]
pub struct RuntimeConfigState {
    handle: RuntimeConfigHandle,
}

impl RuntimeConfigState {
    pub fn new(handle: RuntimeConfigHandle) -> Self {
        Self { handle }
    }

    /// The wrapped handle, for callers that need the coordinator or version.
    pub fn handle(&self) -> &RuntimeConfigHandle {
        &self.handle
    }

    /// Snapshot-first section view with the boot fallback (§2.1, §4.1).
    pub fn view(&self) -> ConfigView<'_> {
        ConfigView::new(Some(self.handle.current()), self.boot_config())
    }

    /// The boot `Config` for sections that have not migrated yet.
    ///
    /// Returns a typed error instead of panicking when the handle was built
    /// without a boot view: the snapshot is then the only source, and every
    /// fallback arm must be able to see that explicitly.
    pub fn legacy_config(&self) -> Result<&Config, LegacyConfigUnavailable> {
        self.handle.legacy_config().ok_or(LegacyConfigUnavailable)
    }

    /// Resolved model catalog from the snapshot, when one is installed.
    pub fn model_catalog(&self) -> Option<Arc<ResolvedCatalog>> {
        self.view().catalog()
    }

    /// Effective default model: workspace, then operator, then boot.
    ///
    /// The value is owned because the handle serves the snapshot as a
    /// temporary `Arc` clone; a borrowed `&str` could not outlive this call.
    pub fn default_model(&self) -> Option<String> {
        self.view().default_model().map(Cow::into_owned)
    }

    /// Plugin enabled flag: the snapshot entry wins per id, then boot.
    ///
    /// `None` means neither layer knows the id; it is not the same as a known
    /// id that is disabled (`Some(false)`).
    pub fn plugin_enabled(&self, id: &str) -> Option<bool> {
        self.view()
            .plugins()
            .activation(id)
            .map(|activation| activation.enabled)
    }

    /// Change notification for one subscriber (version-polling receiver).
    pub fn subscribe(&self) -> VersionReceiver {
        self.handle.subscribe()
    }

    /// Boot config for the view, or an empty stand-in when none is attached.
    fn boot_config(&self) -> &Config {
        self.handle.legacy_config().unwrap_or_else(empty_boot)
    }
}

/// Empty boot config for handles that carry no legacy view.
///
/// Only `RuntimeConfigState::view` reaches this: with a snapshot installed the
/// boot fallback is consulted solely for ids the snapshot does not set, and an
/// empty table truthfully means "unset" when no boot config exists.
fn empty_boot() -> &'static Config {
    static EMPTY: OnceLock<Config> = OnceLock::new();
    EMPTY.get_or_init(Config::default)
}

/// Anything that can hand a handler the runtime configuration adapter.
///
/// This file implements it for [`WithRuntimeConfig`] only. Implementing it for
/// `AppState` is the gated wiring step (§2.1 step 6): it needs the
/// compatibility field on `AppStateFields` and the unfrozen
/// `phoenix-api/src/lib.rs`.
pub trait RuntimeConfigAccess {
    fn runtime_config(&self) -> &RuntimeConfigState;

    /// Shorthand for `self.runtime_config().view()`.
    fn config_view(&self) -> ConfigView<'_> {
        self.runtime_config().view()
    }
}

/// A route surface plus the runtime configuration it reads.
///
/// Routes adopt the adapter incrementally: wrap the existing state type in
/// this generic instead of changing `AppState` (which is frozen, §2.1), and
/// migrated handlers call `runtime_config()` while the rest keep reading the
/// boot config.
#[derive(Clone, Debug)]
pub struct WithRuntimeConfig<S> {
    inner: S,
    runtime_config: RuntimeConfigState,
}

impl<S> WithRuntimeConfig<S> {
    pub fn new(inner: S, runtime_config: RuntimeConfigState) -> Self {
        Self {
            inner,
            runtime_config,
        }
    }

    /// The wrapped route state.
    pub fn inner(&self) -> &S {
        &self.inner
    }

    /// Unwrap the route state, discarding the runtime configuration adapter.
    pub fn into_inner(self) -> S {
        self.inner
    }
}

impl<S> RuntimeConfigAccess for WithRuntimeConfig<S> {
    fn runtime_config(&self) -> &RuntimeConfigState {
        &self.runtime_config
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use phoenix_config::runtime_config::coordinator::{ConfigCoordinator, ReloadSource};
    use phoenix_config::runtime_config::snapshot::RuntimeConfig;
    use phoenix_config::{ModelConfig, ProviderConfig};
    use phoenix_core::ProviderKind;
    use phoenix_plugin_sdk::PluginActivation;

    use super::*;

    /// A valid candidate built through the committed boot adapter, so the
    /// coordinator's whole-candidate validation accepts it.
    fn valid_snapshot() -> RuntimeConfig {
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "local".into(),
            kind: ProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".into(),
            ..ProviderConfig::default()
        });
        config.models.push(ModelConfig {
            id: "local/llama".into(),
            provider: "local".into(),
            model: "llama".into(),
            display_name: "Llama".into(),
            ..ModelConfig::default()
        });
        config.default_model = Some("local/llama".into());
        RuntimeConfig::from_boot(&config)
    }

    fn activation(enabled: bool) -> PluginActivation {
        PluginActivation {
            enabled,
            ..PluginActivation::default()
        }
    }

    fn handle_with_boot(coordinator: &Arc<ConfigCoordinator>, boot: Config) -> RuntimeConfigHandle {
        RuntimeConfigHandle::new(Arc::clone(coordinator)).with_legacy_config(boot)
    }

    #[test]
    fn view_reads_the_published_snapshot() {
        let coordinator = Arc::new(ConfigCoordinator::new(valid_snapshot()));
        let state = RuntimeConfigState::new(handle_with_boot(&coordinator, Config::default()));

        let view = state.view();
        let snapshot = coordinator.snapshot();
        assert!(view.snapshot().is_some(), "the boot snapshot is available");
        assert!(Arc::ptr_eq(
            &view.models().expect("snapshot models"),
            &snapshot.model_catalog.models
        ));
        assert_eq!(view.default_model().as_deref(), Some("local/llama"));

        coordinator
            .apply(valid_snapshot(), ReloadSource::FileWatcher)
            .expect("valid candidate");
        let view = state.view();
        assert_eq!(
            view.snapshot().expect("applied snapshot").version,
            1,
            "the view follows the coordinator's latest snapshot"
        );
    }

    #[test]
    fn legacy_config_is_the_boot_view_or_a_typed_error() {
        let coordinator = Arc::new(ConfigCoordinator::new(valid_snapshot()));
        let mut boot = Config::default();
        boot.server.port = 19444;

        let with_boot = RuntimeConfigState::new(handle_with_boot(&coordinator, boot.clone()));
        assert_eq!(
            with_boot.legacy_config().expect("boot view").server.port,
            19444
        );

        let without_boot =
            RuntimeConfigState::new(RuntimeConfigHandle::new(Arc::clone(&coordinator)));
        assert_eq!(
            without_boot.legacy_config().unwrap_err(),
            LegacyConfigUnavailable
        );
        assert!(
            without_boot.view().snapshot().is_some(),
            "the snapshot still renders without a boot view"
        );
    }

    #[test]
    fn plugin_enabled_merges_snapshot_first_over_boot() {
        let mut snapshot_config = Config::default();
        snapshot_config
            .plugins
            .insert("phoenix.alpha".into(), activation(false));
        snapshot_config
            .plugins
            .insert("phoenix.gamma".into(), activation(true));

        let boot = Config {
            plugins: BTreeMap::from([
                ("phoenix.alpha".to_string(), activation(true)),
                ("phoenix.beta".to_string(), activation(true)),
            ]),
            ..Config::default()
        };

        let coordinator = Arc::new(ConfigCoordinator::new(RuntimeConfig::from_boot(
            &snapshot_config,
        )));
        let state = RuntimeConfigState::new(handle_with_boot(&coordinator, boot));

        assert_eq!(
            state.plugin_enabled("phoenix.alpha"),
            Some(false),
            "the snapshot disables alpha"
        );
        assert_eq!(
            state.plugin_enabled("phoenix.beta"),
            Some(true),
            "an untouched boot value is kept"
        );
        assert_eq!(
            state.plugin_enabled("phoenix.gamma"),
            Some(true),
            "the snapshot adds gamma"
        );
        assert_eq!(
            state.plugin_enabled("phoenix.missing"),
            None,
            "an unknown id is not the same as a disabled one"
        );

        let mut next = valid_snapshot();
        next.plugins
            .plugins
            .insert("phoenix.beta".into(), activation(false));
        coordinator
            .apply(next, ReloadSource::AdminApi)
            .expect("valid candidate");
        assert_eq!(
            state.plugin_enabled("phoenix.beta"),
            Some(false),
            "the applied snapshot wins over boot"
        );
    }

    #[test]
    fn subscribe_observes_a_version_bump_after_apply() {
        let coordinator = Arc::new(ConfigCoordinator::new(valid_snapshot()));
        let state = RuntimeConfigState::new(handle_with_boot(&coordinator, Config::default()));
        let mut receiver = state.subscribe();
        assert_eq!(receiver.last_seen(), 0);
        assert_eq!(receiver.changed_timeout(Duration::from_millis(20)), None);

        coordinator
            .apply(valid_snapshot(), ReloadSource::AdminApi)
            .expect("valid candidate");
        assert_eq!(receiver.changed_timeout(Duration::from_secs(2)), Some(1));
    }

    #[test]
    fn the_wrapper_exposes_the_same_runtime_state() {
        let state = RuntimeConfigState::new(RuntimeConfigHandle::new(Arc::new(
            ConfigCoordinator::new(valid_snapshot()),
        )));
        let wrapper = WithRuntimeConfig::new(7u32, state.clone());

        assert!(std::ptr::eq(wrapper.runtime_config(), &state));
        assert!(std::ptr::eq(
            wrapper.config_view().snapshot().expect("snapshot"),
            state.view().snapshot().expect("snapshot")
        ));
        assert_eq!(*wrapper.inner(), 7);
        assert_eq!(wrapper.into_inner(), 7);
    }
}
