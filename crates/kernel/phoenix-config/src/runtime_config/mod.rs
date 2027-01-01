//! Runtime configuration: immutable snapshot, precedence, coordination and
//! watching.
//!
//! This is additive Phase 1 of the runtime-configuration plan. Nothing here
//! participates in `Config::load` or the server yet; [`RuntimeConfig::from_boot`]
//! is the adapter a follow-up uses to populate the snapshot from the existing
//! startup configuration with no behavior change.
//!
//! - [`snapshot`] - the immutable [`RuntimeConfig`] and its sections
//! - [`precedence`] - the pure `AdminApi` > Environment > Operator > Workspace >
//!   `RepoDefaults` merge
//! - [`coordinator`] - the single writer that validates and atomically swaps
//! - [`watch`] - the debounced, resilient file watcher

pub mod coordinator;
pub mod handle;
pub mod precedence;
pub mod snapshot;
pub mod view;
pub mod watch;

#[cfg(test)]
mod test_support;

pub use coordinator::{Applied, ConfigCoordinator, ReloadRejected, ReloadSource};
pub use handle::{RuntimeConfigHandle, VersionReceiver};
pub use precedence::{
    resolve_layers, ConfigLayers, Layer, LayerError, LayerSource, WorkspaceOverrides,
};
pub use snapshot::{
    catalog_covers_legacy, ModelCatalogSection, OperatorSelections, PluginEnablement,
    RuntimeConfig, Section, SectionError, WorkspaceSettings,
};
pub use view::{ConfigView, ModelSource, SectionSource};
pub use watch::{
    backoff_delay, read_target_layers, reload_from_targets, reload_from_targets_with_source,
    spawn_watcher, spawn_watcher_with_baseline, DebounceAction, Debouncer, ReloadOutcome,
    RuntimeWatchHandle, TargetError, TargetErrorKind, WatchParams, WatchTargets,
    DEFAULT_BACKOFF_BASE, DEFAULT_BACKOFF_MAX, DEFAULT_DEBOUNCE, DEFAULT_POLL_INTERVAL,
};
