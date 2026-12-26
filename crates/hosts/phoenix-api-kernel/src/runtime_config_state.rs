//! Runtime-configuration adapter carried by [`crate::AppStateFields`].
//!
//! This module is the `(a) AppState - adapter before deletion` step of the
//! runtime-configuration integration architecture
//! (`docs/superpowers/specs/2026-12-06-runtime-config-integration-architecture.md`,
//! §2.1 and §4). It wraps [`RuntimeConfigHandle`] in the shape `AppState`
//! exposes through `phoenix-api`'s `RuntimeConfigAccess` trait. The type is
//! defined here because [`crate::AppStateFields`] carries it; `phoenix-api`
//! re-exports it under its historical `runtime_config_state` path.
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

use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use phoenix_config::runtime_config::coordinator::ConfigCoordinator;
use phoenix_config::runtime_config::handle::{RuntimeConfigHandle, VersionReceiver};
use phoenix_config::runtime_config::snapshot::RuntimeConfig;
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

    /// Compatibility constructor for call sites that only have the boot
    /// `Config` (the `None` fallback of the single `AppStateFields` literal).
    ///
    /// The boot configuration becomes both the initial published snapshot
    /// ([`RuntimeConfig::from_boot`]) and the legacy fallback, so every read
    /// that has not migrated yet keeps its exact boot value. When the host has
    /// a running coordinator, [`Self::from_coordinator`] is the authority
    /// instead.
    #[must_use]
    pub fn from_boot(boot: &Config) -> Self {
        let coordinator = Arc::new(ConfigCoordinator::new(RuntimeConfig::from_boot(boot)));
        Self::new(RuntimeConfigHandle::new(coordinator).with_legacy_config(boot.clone()))
    }

    /// Build the adapter around the host's live coordinator and boot config.
    ///
    /// The coordinator is the authority: every accessor reads
    /// [`ConfigCoordinator::snapshot`] through the handle, so a reload
    /// published by the file watcher or the admin API after construction is
    /// visible without rebuilding the state. The boot `Config` is attached
    /// only as the compatibility fallback for sections that have not migrated
    /// yet, exactly like [`Self::from_boot`], so [`Self::legacy_config`]
    /// succeeds on the serve path.
    #[must_use]
    pub fn from_coordinator(coordinator: Arc<ConfigCoordinator>, boot: &Config) -> Self {
        Self::new(RuntimeConfigHandle::new(coordinator).with_legacy_config(boot.clone()))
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
        match self.handle.legacy_config() {
            Some(config) => config,
            None => empty_boot(),
        }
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

#[cfg(test)]
mod tests {
    use phoenix_config::runtime_config::coordinator::{ConfigCoordinator, ReloadSource};
    use phoenix_config::{ModelConfig, ProviderConfig, ToolsetConfig};
    use phoenix_core::ProviderKind;

    use super::*;

    /// A boot configuration with one resolvable model, so the snapshot it
    /// produces passes the coordinator's whole-candidate validation.
    fn valid_config() -> Config {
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
        config
    }

    /// A valid candidate that changes only one workspace toolset, so the
    /// change is observable through the adapter without touching the catalog.
    fn candidate(toolset: &str) -> RuntimeConfig {
        let mut candidate = RuntimeConfig::from_boot(&valid_config());
        candidate
            .workspace
            .toolsets
            .insert(toolset.to_string(), ToolsetConfig::default());
        candidate
    }

    #[test]
    fn coordinator_state_follows_published_reloads_without_rebuilding() {
        let coordinator = Arc::new(ConfigCoordinator::new(RuntimeConfig::from_boot(
            &valid_config(),
        )));
        coordinator
            .apply(candidate("alpha"), ReloadSource::AdminApi)
            .expect("valid candidate");

        let mut boot = Config::default();
        boot.server.port = 19444;
        let state = RuntimeConfigState::from_coordinator(Arc::clone(&coordinator), &boot);

        assert_eq!(
            state.legacy_config().expect("boot view").server.port,
            19444,
            "the boot configuration stays attached as the fallback"
        );
        assert_eq!(state.handle().version(), coordinator.version());
        let view = state.view();
        assert_eq!(
            view.snapshot().map(|snapshot| snapshot.version),
            Some(coordinator.version()),
            "the state reads the coordinator's published snapshot"
        );
        assert!(
            view.toolsets()
                .snapshot()
                .is_some_and(|toolsets| toolsets.contains_key("alpha")),
            "the applied candidate is visible through the existing state"
        );

        coordinator
            .apply(candidate("beta"), ReloadSource::AdminApi)
            .expect("valid candidate");

        assert_eq!(state.handle().version(), coordinator.version());
        let view = state.view();
        assert_eq!(
            view.snapshot().map(|snapshot| snapshot.version),
            Some(coordinator.version())
        );
        let toolsets = view.toolsets();
        let toolsets = toolsets.snapshot().expect("snapshot workspace");
        assert!(
            toolsets.contains_key("beta"),
            "the second apply is visible without rebuilding the state"
        );
        assert!(
            !toolsets.contains_key("alpha"),
            "the whole snapshot was swapped, not merged in place"
        );
    }
}
