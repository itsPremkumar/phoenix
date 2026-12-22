//! Cheap, clonable reader handle over the runtime configuration snapshot.
//!
//! [`RuntimeConfigHandle`] is the read half of the single-writer
//! [`ConfigCoordinator`]: every read clones one `Arc`, never the configuration,
//! and never holds a lock across an `await`. Writers keep using the
//! coordinator; the handle only adds change notification and the temporary
//! boot-`Config` compatibility accessor.
//!
//! ## Subscription without a tokio dependency
//!
//! `phoenix-config` does not depend on `tokio`, and the committed
//! [`ConfigCoordinator`] exposes no watch channel, so
//! [`RuntimeConfigHandle::subscribe`] returns a [`VersionReceiver`] that polls
//! [`ConfigCoordinator::version`] at a short bounded interval. If the
//! coordinator later grows one additively:
//!
//! ```ignore
//! impl ConfigCoordinator {
//!     pub fn subscribe(&self) -> tokio::sync::watch::Receiver<Arc<RuntimeConfig>> {
//!         self.watch.subscribe()
//!     }
//! }
//! ```
//!
//! the handle can return that receiver instead, or wrap it behind the same
//! `changed_timeout` API, without touching call sites. Polling coalesces
//! intermediate versions: a receiver always observes the latest monotonic
//! version, never a stale one and never a half-applied snapshot.
//!
//! This file is inert until the runtime-config gate (G1) is recorded:
//! `runtime_config/mod.rs` does not declare it yet.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::coordinator::ConfigCoordinator;
use super::snapshot::RuntimeConfig;
use crate::Config;

/// How often a [`VersionReceiver`] re-checks the coordinator version.
pub const DEFAULT_VERSION_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Cheap reader over the published runtime snapshot.
///
/// Cloning the handle clones two `Arc`s; it never copies the configuration.
#[derive(Clone)]
pub struct RuntimeConfigHandle {
    coordinator: Arc<ConfigCoordinator>,
    /// The boot `Config` for the adapter-before-deletion window (architecture
    /// §4.2). `None` when the process has no legacy view (tests, embedded
    /// consumers).
    legacy: Option<Arc<Config>>,
}

impl std::fmt::Debug for RuntimeConfigHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeConfigHandle")
            .field("version", &self.version())
            .field("coordinator", &self.coordinator)
            .field("legacy", &self.legacy.as_ref().map(|_| "Config"))
            .finish()
    }
}

impl RuntimeConfigHandle {
    /// Wrap the coordinator. The handle is read-only; writers keep their own
    /// clone of the same `Arc`.
    pub fn new(coordinator: Arc<ConfigCoordinator>) -> Self {
        Self {
            coordinator,
            legacy: None,
        }
    }

    /// Attach the boot [`Config`] for the compatibility accessor.
    ///
    /// The value is kept for the process lifetime, exactly like the boot
    /// configuration it shadows, so callers can borrow it without cloning.
    #[must_use]
    pub fn with_legacy_config(mut self, boot: impl Into<Arc<Config>>) -> Self {
        self.legacy = Some(boot.into());
        self
    }

    /// The current immutable snapshot: one `Arc` clone, no lock held after the
    /// call returns.
    #[must_use]
    pub fn current(&self) -> Arc<RuntimeConfig> {
        self.coordinator.snapshot()
    }

    /// Monotonic version of the published snapshot (`0` = boot).
    #[must_use]
    pub fn version(&self) -> u64 {
        self.coordinator.version()
    }

    /// The coordinator, for writers (admin API, watcher, startup).
    #[must_use]
    pub fn coordinator(&self) -> &Arc<ConfigCoordinator> {
        &self.coordinator
    }

    /// Subscribe to version changes with the default poll interval.
    #[must_use]
    pub fn subscribe(&self) -> VersionReceiver {
        self.subscribe_with_poll_interval(DEFAULT_VERSION_POLL_INTERVAL)
    }

    /// Subscribe to version changes with an explicit poll interval.
    #[must_use]
    pub fn subscribe_with_poll_interval(&self, poll_interval: Duration) -> VersionReceiver {
        VersionReceiver {
            coordinator: Arc::clone(&self.coordinator),
            last_seen: self.coordinator.version(),
            poll_interval,
        }
    }

    /// The boot `Config`, when one was attached.
    ///
    /// This is the adapter-before-deletion path: a migrated call site reads
    /// the snapshot through [`Self::current`] (or the section views in
    /// `view.rs`) and only falls back here while its section still has a
    /// legacy read. Every user of this accessor must have a deletion gate
    /// (architecture §4.2); once the section is migrated the fallback arm and
    /// this accessor go away.
    #[must_use]
    pub fn legacy_config(&self) -> Option<&Config> {
        self.legacy.as_deref()
    }
}

/// Change notification for one subscriber, `watch::Receiver`-shaped.
///
/// `last_seen` starts at the version that was live when [`RuntimeConfigHandle::subscribe`]
/// ran, so a change that happened before subscribing is not replayed.
#[derive(Clone)]
pub struct VersionReceiver {
    coordinator: Arc<ConfigCoordinator>,
    last_seen: u64,
    poll_interval: Duration,
}

impl std::fmt::Debug for VersionReceiver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VersionReceiver")
            .field("coordinator", &"<config coordinator>")
            .field("last_seen", &self.last_seen)
            .field("poll_interval", &self.poll_interval)
            .finish()
    }
}

impl VersionReceiver {
    /// The last version this receiver observed.
    #[must_use]
    pub fn last_seen(&self) -> u64 {
        self.last_seen
    }

    /// Whether a newer version is live right now.
    #[must_use]
    pub fn has_changed(&self) -> bool {
        self.coordinator.version() != self.last_seen
    }

    /// Block until a version other than `last_seen` is published.
    ///
    /// Intermediate versions may be coalesced: the returned value is always
    /// the latest published version.
    pub fn changed(&mut self) -> u64 {
        loop {
            let version = self.coordinator.version();
            if version != self.last_seen {
                self.last_seen = version;
                return version;
            }
            std::thread::sleep(self.poll_interval);
        }
    }

    /// Bounded variant of [`Self::changed`]: `None` means no change was
    /// published before the timeout.
    pub fn changed_timeout(&mut self, timeout: Duration) -> Option<u64> {
        let deadline = Instant::now() + timeout;
        loop {
            let version = self.coordinator.version();
            if version != self.last_seen {
                self.last_seen = version;
                return Some(version);
            }
            let now = Instant::now();
            if now >= deadline {
                return None;
            }
            std::thread::sleep(
                self.poll_interval
                    .min(deadline.saturating_duration_since(now)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use phoenix_core::ProviderKind;

    use super::*;
    use crate::runtime_config::coordinator::ReloadSource;
    use crate::{ModelConfig, ProviderConfig};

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

    fn new_coordinator() -> Arc<ConfigCoordinator> {
        Arc::new(ConfigCoordinator::new(valid_snapshot()))
    }

    #[test]
    fn clones_share_one_snapshot_and_one_legacy_view() {
        let coordinator = new_coordinator();
        let boot = Config {
            default_model: Some("legacy/model".into()),
            ..Config::default()
        };
        let handle = RuntimeConfigHandle::new(Arc::clone(&coordinator)).with_legacy_config(boot);
        let clone = handle.clone();

        assert!(Arc::ptr_eq(&handle.current(), &clone.current()));
        assert!(Arc::ptr_eq(&handle.current(), &coordinator.snapshot()));
        assert_eq!(handle.version(), clone.version());
        assert!(std::ptr::eq(
            handle.legacy_config().expect("legacy view"),
            clone.legacy_config().expect("legacy view")
        ));
    }

    #[test]
    fn version_reads_are_monotonic_across_applies() {
        let coordinator = new_coordinator();
        let handle = RuntimeConfigHandle::new(Arc::clone(&coordinator));
        assert_eq!(handle.version(), 0);

        let first = coordinator
            .apply(valid_snapshot(), ReloadSource::FileWatcher)
            .expect("valid candidate");
        assert_eq!(first.version, 1);
        assert_eq!(handle.version(), 1);

        let second = coordinator
            .apply(valid_snapshot(), ReloadSource::AdminApi)
            .expect("valid candidate");
        assert_eq!(second.version, 2);
        assert_eq!(handle.version(), 2);
        assert_eq!(handle.current().version, 2);
    }

    #[test]
    fn subscribe_notifies_on_apply_and_coalesces_to_the_latest_version() {
        let coordinator = new_coordinator();
        let handle = RuntimeConfigHandle::new(Arc::clone(&coordinator));
        let mut receiver = handle.subscribe();
        assert_eq!(receiver.last_seen(), 0);
        assert!(!receiver.has_changed());
        assert_eq!(receiver.changed_timeout(Duration::from_millis(20)), None);

        coordinator
            .apply(valid_snapshot(), ReloadSource::FileWatcher)
            .expect("valid candidate");
        assert_eq!(receiver.changed_timeout(Duration::from_secs(2)), Some(1));
        assert!(!receiver.has_changed());

        coordinator
            .apply(valid_snapshot(), ReloadSource::AdminApi)
            .expect("valid candidate");
        coordinator
            .apply(valid_snapshot(), ReloadSource::AdminApi)
            .expect("valid candidate");
        assert_eq!(
            receiver.changed_timeout(Duration::from_secs(2)),
            Some(3),
            "the receiver observes the latest version, not every intermediate one"
        );
    }

    #[test]
    fn legacy_config_is_absent_without_a_boot_view() {
        let handle = RuntimeConfigHandle::new(new_coordinator());
        assert!(handle.legacy_config().is_none());
    }
}
