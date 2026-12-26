//! `AppState` access to runtime configuration.
//!
//! This module is the `(a) AppState - adapter before deletion` step of the
//! runtime-configuration integration architecture
//! (`docs/superpowers/specs/2026-12-06-runtime-config-integration-architecture.md`,
//! §2.1 and §4). The adapter type itself lives in `phoenix-api-kernel`
//! (`runtime_config_state`), next to `AppStateFields`, which carries it; this
//! module re-exports it under its historical path and owns
//! [`RuntimeConfigAccess`] plus its `AppState` implementation.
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
//! Declared from `phoenix-api/src/lib.rs`. `AppStateFields` carries the
//! adapter, and the single `AppStateFields` literal in
//! `router_with_extras` builds it from the host's coordinator when
//! `Extras::runtime_config` provides one
//! (`RuntimeConfigState::from_coordinator`, with the boot configuration as
//! the compatibility fallback) and from the boot configuration otherwise
//! (`RuntimeConfigState::from_boot`). Verification:
//! `cargo test -p phoenix-api -j 1 runtime_config_state`.

use phoenix_config::runtime_config::view::ConfigView;

pub use phoenix_api_kernel::runtime_config_state::{LegacyConfigUnavailable, RuntimeConfigState};

use crate::AppState;

/// Anything that can hand a handler the runtime configuration adapter.
///
/// Implemented for [`AppState`] (the kernel carries the adapter field) and for
/// [`WithRuntimeConfig`] (route surfaces that adopt the adapter incrementally).
pub trait RuntimeConfigAccess {
    fn runtime_config(&self) -> &RuntimeConfigState;

    /// Shorthand for `self.runtime_config().view()`.
    fn config_view(&self) -> ConfigView<'_> {
        self.runtime_config().view()
    }
}

impl RuntimeConfigAccess for AppState {
    fn runtime_config(&self) -> &RuntimeConfigState {
        &self.runtime_config
    }
}

/// A route surface plus the runtime configuration it reads.
///
/// Routes that cannot reach `AppState`'s adapter directly wrap their state in
/// this generic, and migrated handlers call `runtime_config()` while the rest
/// keep reading the boot config.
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
    use std::sync::Arc;
    use std::time::Duration;

    use phoenix_config::runtime_config::coordinator::{ConfigCoordinator, ReloadSource};
    use phoenix_config::runtime_config::handle::RuntimeConfigHandle;
    use phoenix_config::runtime_config::snapshot::RuntimeConfig;
    use phoenix_config::{Config, ModelConfig, ProviderConfig};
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
            base_url: phoenix_config::ports::ollama_base_url(),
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

        // A clone cannot share the local's address; what must be shared is the
        // coordinator the handle reads from.
        assert!(Arc::ptr_eq(
            wrapper.runtime_config().handle().coordinator(),
            state.handle().coordinator()
        ));
        assert!(std::ptr::eq(
            wrapper.config_view().snapshot().expect("snapshot"),
            state.view().snapshot().expect("snapshot")
        ));
        assert_eq!(*wrapper.inner(), 7);
        assert_eq!(wrapper.into_inner(), 7);
    }

    #[test]
    fn boot_adapter_keeps_legacy_reads_and_the_accessor_returns_the_same_snapshot() {
        let mut boot = Config::default();
        boot.server.port = 19444;
        let state = RuntimeConfigState::from_boot(&boot);

        assert_eq!(
            state.legacy_config().expect("boot view").server.port,
            19444,
            "unmigrated reads still see the boot configuration"
        );

        let wrapper = WithRuntimeConfig::new((), state.clone());
        // A clone cannot share the local's address; what must be shared is the
        // coordinator the handle reads from.
        assert!(Arc::ptr_eq(
            wrapper.runtime_config().handle().coordinator(),
            state.handle().coordinator()
        ));
        assert!(std::ptr::eq(
            wrapper.config_view().snapshot().expect("boot snapshot"),
            &*state.handle().current()
        ));
    }
}
