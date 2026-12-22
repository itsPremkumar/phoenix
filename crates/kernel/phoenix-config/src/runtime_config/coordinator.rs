//! Single-writer coordination of runtime configuration reloads.
//!
//! [`ConfigCoordinator`] owns the published snapshot. Every writer (file
//! watcher, admin API, environment re-read) goes through [`ConfigCoordinator::apply`],
//! which serializes reloads, validates the whole candidate, and only then
//! swaps one immutable [`RuntimeConfig`] pointer. A rejected candidate leaves
//! the previous snapshot untouched.
//!
//! ## Atomic swap
//!
//! The snapshot is served from `RwLock<Arc<RuntimeConfig>>`: readers take the
//! read lock just long enough to clone the `Arc`, then release it before doing
//! any work. `arc-swap` is not a workspace dependency, so this uses the
//! standard library only; the cost is one uncontended read lock per request,
//! and no reader ever holds a lock while awaiting.

use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use super::snapshot::{RuntimeConfig, Section, SectionError};

/// What triggered a reload. Used in the structured event fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReloadSource {
    Boot,
    FileWatcher,
    AdminApi,
}

impl ReloadSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ReloadSource::Boot => "boot",
            ReloadSource::FileWatcher => "file_watcher",
            ReloadSource::AdminApi => "admin_api",
        }
    }
}

impl std::fmt::Display for ReloadSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A published reload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub version: u64,
    pub source: ReloadSource,
    pub sections: Vec<Section>,
}

/// Why a candidate was not published. The previous snapshot stays live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReloadRejected {
    pub source: ReloadSource,
    pub failures: Vec<SectionError>,
    pub kept_version: u64,
}

impl std::fmt::Display for ReloadRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "runtime config reload from {} rejected at version {}: {:?}",
            self.source, self.kept_version, self.failures
        )
    }
}

impl std::error::Error for ReloadRejected {}

/// The one writer/owner of the published runtime snapshot.
///
/// `apply` takes the writer mutex for the whole validate-and-swap sequence, so
/// two sources can never interleave half-applied states. Readers never take
/// that mutex.
#[derive(Debug)]
pub struct ConfigCoordinator {
    snapshot: RwLock<Arc<RuntimeConfig>>,
    /// Monotonic version of the last published snapshot. Guarded by the
    /// writer mutex so validation and publication see one consistent value.
    published_version: Mutex<u64>,
    last_applied_at: RwLock<Option<Instant>>,
}

impl ConfigCoordinator {
    /// Wrap an already-built snapshot (normally [`RuntimeConfig::from_boot`]).
    /// The boot snapshot is trusted: it is the last-good baseline, not a
    /// candidate, so it is not re-validated here.
    #[must_use]
    pub fn new(initial: RuntimeConfig) -> Self {
        let version = initial.version;
        Self {
            snapshot: RwLock::new(Arc::new(initial)),
            published_version: Mutex::new(version),
            last_applied_at: RwLock::new(None),
        }
    }

    /// Cheap read-side snapshot: clones one `Arc`, not the configuration.
    pub fn snapshot(&self) -> Arc<RuntimeConfig> {
        let guard = self
            .snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(&guard)
    }

    /// Version of the currently published snapshot.
    pub fn version(&self) -> u64 {
        self.snapshot().version
    }

    /// When the last successful reload happened, if any.
    pub fn last_applied_at(&self) -> Option<Instant> {
        *self
            .last_applied_at
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Validate the whole candidate, then publish it atomically.
    ///
    /// On failure every issue is reported with a structured
    /// `config.reload.rejected` warning and the previous snapshot stays live.
    /// On success the version counter increments and
    /// `config.snapshot.loaded` is emitted.
    ///
    /// # Errors
    ///
    /// Returns [`ReloadRejected`] carrying the kept version and the validation
    /// failures when the candidate does not validate.
    pub fn apply(
        &self,
        candidate: RuntimeConfig,
        source: ReloadSource,
    ) -> Result<Applied, ReloadRejected> {
        let mut published = self
            .published_version
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let kept_version = *published;

        let failures = candidate.validate();
        if !failures.is_empty() {
            for failure in &failures {
                tracing::warn!(
                    event = "config.reload.rejected",
                    source = %source,
                    section = failure.section.as_str(),
                    reason = %failure.reason,
                    kept_version,
                );
            }
            return Err(ReloadRejected {
                source,
                failures,
                kept_version,
            });
        }

        let version = kept_version.saturating_add(1);
        let mut candidate = candidate;
        candidate.version = version;
        let sections = RuntimeConfig::sections().to_vec();

        {
            let mut guard = self
                .snapshot
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *guard = Arc::new(candidate);
        }
        *published = version;
        *self
            .last_applied_at
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now());

        let section_list = sections
            .iter()
            .map(|section| section.as_str())
            .collect::<Vec<_>>()
            .join(",");
        tracing::info!(
            event = "config.snapshot.loaded",
            sections = %section_list,
            source = %source,
            version,
        );

        Ok(Applied {
            version,
            source,
            sections,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex as StdMutex;
    use std::time::Duration;

    use phoenix_model_config::schema::{
        Capabilities, CostPerMillion, Defaults, ModelEntry, ModelsConfig, OperatorConfig, Profile,
        ProviderEntry, ProvidersConfig,
    };

    use super::*;
    use crate::runtime_config::snapshot::{
        ModelCatalogSection, OperatorSelections, PluginEnablement, WorkspaceSettings,
    };

    fn valid_snapshot() -> RuntimeConfig {
        let models = ModelsConfig {
            schema_version: 1,
            models: vec![ModelEntry {
                canonical_id: "p/m".into(),
                provider: "p".into(),
                upstream_name: "m".into(),
                display_name: "M".into(),
                context_window: 1,
                max_output_tokens: 1,
                cost_per_million: CostPerMillion::default(),
                capabilities: Capabilities::default(),
                tags: Vec::new(),
                tiers: Vec::new(),
                enabled: true,
            }],
            aliases: BTreeMap::default(),
        };
        let providers = ProvidersConfig {
            schema_version: 1,
            providers: vec![ProviderEntry {
                id: "p".into(),
                base_url: "https://example.invalid/v1".into(),
                ..ProviderEntry::default()
            }],
            shared_env: BTreeMap::default(),
        };
        let operator = OperatorConfig {
            schema_version: 1,
            profile: "default".into(),
            defaults: Defaults {
                default_provider: "p".into(),
                ..Defaults::default()
            },
            profiles: BTreeMap::from([(
                "default".into(),
                Profile {
                    default_model: "p/m".into(),
                    ..Profile::default()
                },
            )]),
        };
        RuntimeConfig {
            version: 0,
            model_catalog: ModelCatalogSection::new(models, providers),
            operator: OperatorSelections::new(operator),
            plugins: PluginEnablement::default(),
            workspace: WorkspaceSettings::default(),
        }
    }

    #[derive(Default)]
    struct FieldCollector {
        fields: Vec<String>,
    }

    impl tracing::field::Visit for FieldCollector {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.fields.push(format!("{}={value:?}", field.name()));
        }
    }

    /// Minimal event capture so tests can assert structured event fields
    /// without pulling in `tracing-subscriber`.
    #[derive(Clone, Default)]
    struct EventCapture {
        events: Arc<StdMutex<Vec<String>>>,
    }

    impl tracing::Subscriber for EventCapture {
        fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            let mut collector = FieldCollector::default();
            event.record(&mut collector);
            self.events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(collector.fields.join(" "));
        }

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}
    }

    /// Capture the tracing events emitted by `run` on this thread only.
    fn capture_events<T>(run: impl FnOnce() -> T) -> (T, String) {
        let capture = EventCapture::default();
        let result = tracing::subscriber::with_default(capture.clone(), || {
            // Sibling tests may have evaluated these callsites before this
            // subscriber existed; force interest to re-evaluate.
            tracing::callsite::rebuild_interest_cache();
            run()
        });
        let output = capture
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .join("\n");
        (result, output)
    }

    #[test]
    fn apply_increments_the_version_and_swaps_the_snapshot() {
        let coordinator = ConfigCoordinator::new(valid_snapshot());
        assert_eq!(coordinator.version(), 0);

        let first = coordinator
            .apply(valid_snapshot(), ReloadSource::FileWatcher)
            .expect("valid candidate");
        assert_eq!(first.version, 1);
        assert_eq!(first.sections.len(), 4);
        assert_eq!(coordinator.version(), 1);

        let second = coordinator
            .apply(valid_snapshot(), ReloadSource::AdminApi)
            .expect("valid candidate");
        assert_eq!(second.version, 2);
        assert_eq!(coordinator.version(), 2);
    }

    #[test]
    fn a_rejected_candidate_keeps_the_previous_snapshot_and_emits_an_event() {
        let coordinator = ConfigCoordinator::new(valid_snapshot());
        let before = coordinator.snapshot();

        let mut invalid = valid_snapshot();
        invalid.workspace.default_model = Some("missing/model".into());
        let (result, output) =
            capture_events(|| coordinator.apply(invalid, ReloadSource::AdminApi));

        let rejected = result.expect_err("unresolved default must be rejected");
        assert_eq!(rejected.kept_version, 0);
        assert_eq!(rejected.failures[0].section, Section::WorkspaceSettings);
        assert_eq!(coordinator.version(), 0);
        assert!(
            Arc::ptr_eq(&before, &coordinator.snapshot()),
            "the previous snapshot must stay installed"
        );
        assert!(output.contains("config.reload.rejected"), "{output}");
        assert!(output.contains("workspace_settings"), "{output}");
        assert!(output.contains("admin_api"), "{output}");
    }

    #[test]
    fn a_successful_apply_emits_the_loaded_event() {
        let coordinator = ConfigCoordinator::new(valid_snapshot());
        let (result, output) =
            capture_events(|| coordinator.apply(valid_snapshot(), ReloadSource::FileWatcher));
        result.expect("valid candidate");
        assert!(output.contains("config.snapshot.loaded"), "{output}");
        assert!(output.contains("model_catalog"), "{output}");
        assert!(output.contains("file_watcher"), "{output}");
        assert!(output.contains("version=1"), "{output}");
    }

    #[test]
    fn concurrent_writers_are_serialized_into_one_monotonic_sequence() {
        let coordinator = Arc::new(ConfigCoordinator::new(valid_snapshot()));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let coordinator = Arc::clone(&coordinator);
            handles.push(std::thread::spawn(move || {
                let mut versions = Vec::new();
                for _ in 0..10 {
                    let applied = coordinator
                        .apply(valid_snapshot(), ReloadSource::AdminApi)
                        .expect("valid candidate");
                    versions.push(applied.version);
                }
                versions
            }));
        }
        let mut versions: Vec<u64> = handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("writer thread"))
            .collect();
        versions.sort_unstable();
        assert_eq!(versions, (1..=40).collect::<Vec<_>>());
        assert_eq!(coordinator.version(), 40);
    }

    #[test]
    fn snapshot_reads_are_cheap_arc_clones() {
        let coordinator = ConfigCoordinator::new(valid_snapshot());
        let first = coordinator.snapshot();
        let second = coordinator.snapshot();
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn last_applied_at_tracks_successful_reloads_only() {
        let coordinator = ConfigCoordinator::new(valid_snapshot());
        assert!(coordinator.last_applied_at().is_none());
        coordinator
            .apply(valid_snapshot(), ReloadSource::FileWatcher)
            .expect("valid candidate");
        let applied_at = coordinator.last_applied_at().expect("timestamp");
        assert!(applied_at.elapsed() < Duration::from_secs(5));

        let mut invalid = valid_snapshot();
        invalid.workspace.default_model = Some("missing/model".into());
        assert!(coordinator.apply(invalid, ReloadSource::AdminApi).is_err());
        assert_eq!(
            coordinator.last_applied_at(),
            Some(applied_at),
            "a rejection must not move the timestamp"
        );
    }
}
