//! Typed plugin service for the runtime model configuration.
//!
//! The handle is additive: nothing registers it in composition yet. Readers
//! clone cheap `Arc`s under a short read lock; reload parses off-lock and
//! installs the new snapshot with one write-lock assignment, so no reader ever
//! observes a half-built config.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

use phoenix_plugin_sdk::ServiceKey;

use super::loader::{load, load_from, LoadError, LoadStatus, ModelConfig, ReloadReport};
use super::locator;
use super::watch::ReloadSink;

/// Typed service key, registered by the host with
/// `ctx.register_service_key(&MODEL_CONFIG_SERVICE, Arc::new(handle))`.
pub static MODEL_CONFIG_SERVICE: ServiceKey<ModelConfigHandle> =
    ServiceKey::new("phoenix.model-config");

/// String form of the service name, useful for permission manifests.
pub const MODEL_CONFIG_SERVICE_NAME: &str = "phoenix.model-config";

/// Health mapping exposed by the config plugin's `health_check()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthStatus {
    Applied,
    Degraded,
    NoConfig,
}

impl HealthStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Degraded => "degraded",
            Self::NoConfig => "no_config",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModelConfigHandle {
    config: Arc<RwLock<ModelConfig>>,
    status: Arc<RwLock<LoadStatus>>,
}

impl ModelConfigHandle {
    /// Wrap an already-built snapshot.
    #[must_use]
    pub fn new(initial: ModelConfig) -> Self {
        let status = LoadStatus::Applied {
            generation: initial.generation,
        };
        Self {
            config: Arc::new(RwLock::new(initial)),
            status: Arc::new(RwLock::new(status)),
        }
    }

    /// Discover, parse and install an initial snapshot from the real env/cwd.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] when discovery, reading, parsing or validation of
    /// the model configuration fails.
    pub fn from_env() -> Result<Self, LoadError> {
        Ok(Self::new(load()?))
    }

    /// Build from the process-wide loader, reusing the memoized snapshot an
    /// earlier `Config::load` already built (the loader caches by source
    /// metadata). Boot therefore parses the authority once, not twice: a
    /// direct `reload()` on a fresh handle bypasses that cache.
    ///
    /// A load failure keeps the empty snapshot and records `NoConfig`, the
    /// same honest status `reload()` reports when there is no last-good
    /// snapshot to keep.
    #[must_use]
    pub fn from_env_cached() -> Self {
        match load() {
            Ok(snapshot) => Self::new(snapshot),
            Err(error) => {
                let handle = Self::new(ModelConfig::empty());
                *handle
                    .status
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = LoadStatus::NoConfig {
                    reason: error.to_string(),
                };
                handle
            }
        }
    }

    /// Read-side access. The read lock is held only for the duration of `f`.
    pub fn with<R>(&self, f: impl FnOnce(&ModelConfig) -> R) -> R {
        let guard = self
            .config
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&guard)
    }

    /// Cheap snapshot: clones the `Arc`s, not the catalog.
    pub fn snapshot(&self) -> ModelConfig {
        self.with(Clone::clone)
    }

    /// Current generation, read under the short config lock.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.with(|config| config.generation)
    }

    #[must_use]
    pub fn status(&self) -> LoadStatus {
        self.status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    #[must_use]
    pub fn health(&self) -> HealthStatus {
        match self.status() {
            LoadStatus::Applied { .. } => HealthStatus::Applied,
            // A rejected candidate leaves the last-good snapshot installed.
            LoadStatus::Rejected { .. } => HealthStatus::Degraded,
            LoadStatus::NoConfig { .. } => HealthStatus::NoConfig,
        }
    }

    /// Re-discover sources, build a candidate off-lock, then swap once.
    /// Invalid candidates keep the last-good snapshot and are reported as
    /// `Rejected`; a discovery failure reports `NoConfig`.
    #[must_use]
    pub fn reload(&self) -> ReloadReport {
        let started_at = SystemTime::now();
        let sources = match locator::discover() {
            Ok(sources) => sources,
            Err(error) => {
                let status = LoadStatus::NoConfig {
                    reason: error.to_string(),
                };
                *self
                    .status
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = status.clone();
                return ReloadReport::new(status, Vec::new(), started_at);
            }
        };
        let changed_paths = sources.paths();
        let kept_generation = self.generation();

        match load_from(&sources, kept_generation.saturating_add(1)) {
            Ok(candidate) => {
                let generation = candidate.generation;
                *self
                    .config
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = candidate;
                let status = LoadStatus::Applied { generation };
                *self
                    .status
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = status.clone();
                ReloadReport::new(status, changed_paths, started_at)
            }
            Err(error) => {
                let status = LoadStatus::Rejected {
                    issues: vec![error.to_string()],
                    kept_generation,
                };
                *self
                    .status
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = status.clone();
                ReloadReport::new(status, changed_paths, started_at)
            }
        }
    }
}

impl ReloadSink for ModelConfigHandle {
    fn current_hashes(&self) -> BTreeMap<PathBuf, String> {
        self.snapshot()
            .provenance
            .provenance
            .iter()
            .map(|(path, stamp)| (path.clone(), stamp.sha256.clone()))
            .collect()
    }

    fn reload(&self) -> ReloadReport {
        ModelConfigHandle::reload(self)
    }
}
