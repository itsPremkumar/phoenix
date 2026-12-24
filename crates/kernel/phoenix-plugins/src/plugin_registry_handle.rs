//! A shareable handle over one [`PluginReloader`] with change notifications.
//!
//! [`PluginRegistryHandle`] is the registry-facing side of a staged reload:
//! live lookups and reloads delegate to the reloader, and every successful
//! publish is announced as a [`RegistryEvent`] on a watch channel so route
//! dispatch, tool tables and status views can rebuild from the new layer.
//!
//! The handle never drops a layer. [`PluginReloader`] keeps every published
//! version under its layer name, and a caller holding an `Arc<PluginLayer>`
//! keeps that version working across a swap. The watch channel is a change
//! signal, not a log: a slow subscriber observes only the latest event and
//! should read [`PluginRegistryHandle::live_ids`] or
//! [`PluginRegistryHandle::layer`] for the full state.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use tokio::sync::watch;

use crate::plugin_reload::{PluginLayer, PluginReloader, ReloadError, ReloadOutcome};

/// What one reload did to the live registry.
///
/// Only [`RegistryEvent::Added`] and [`RegistryEvent::Replaced`] are sent on
/// the handle's watch channel: [`RegistryEvent::Unchanged`] published nothing,
/// so there is nothing for a consumer to rebuild.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryEvent {
    /// The plugin had no live layer and its first version was published.
    Added { plugin_id: String },
    /// A different tree fingerprint replaced the live layer.
    Replaced {
        plugin_id: String,
        from: String,
        to: String,
    },
    /// The tree's fingerprint matched the live layer; nothing was published.
    Unchanged { plugin_id: String },
}

impl RegistryEvent {
    fn from_outcome(plugin_id: &str, outcome: ReloadOutcome) -> Self {
        match outcome {
            ReloadOutcome::Unchanged => Self::Unchanged {
                plugin_id: plugin_id.to_string(),
            },
            ReloadOutcome::Added => Self::Added {
                plugin_id: plugin_id.to_string(),
            },
            ReloadOutcome::Replaced { from, to } => Self::Replaced {
                plugin_id: plugin_id.to_string(),
                from,
                to,
            },
        }
    }

    #[must_use]
    pub fn plugin_id(&self) -> &str {
        match self {
            Self::Added { plugin_id }
            | Self::Replaced { plugin_id, .. }
            | Self::Unchanged { plugin_id } => plugin_id,
        }
    }

    /// Whether this event corresponds to a published layer.
    #[must_use]
    pub fn published(&self) -> bool {
        !matches!(self, Self::Unchanged { .. })
    }
}

/// A snapshot of the registry for status views.
///
/// The fields are read one accessor at a time, so a reload that lands between
/// them may show up in some fields and not others; each field is exact on its
/// own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryStatus {
    /// Ids with a live layer, in stable order.
    pub live_ids: Vec<String>,
    /// Layers published in this process, including non-live versions.
    pub published_layers: usize,
    /// The most recently published event, if any.
    pub latest_event: Option<RegistryEvent>,
}

/// A clonable view of one plugin registry generation.
///
/// Clones share the same [`PluginReloader`], so a reload through any clone is
/// visible through all of them, and they share the same event channel.
#[derive(Clone)]
pub struct PluginRegistryHandle {
    reloader: Arc<PluginReloader>,
    events: watch::Sender<Option<RegistryEvent>>,
}

impl PluginRegistryHandle {
    pub fn new(reloader: Arc<PluginReloader>) -> Self {
        Self {
            reloader,
            events: watch::channel(None).0,
        }
    }

    /// The shared reloader, for callers that need the full layered API.
    #[must_use]
    pub fn reloader(&self) -> &Arc<PluginReloader> {
        &self.reloader
    }

    /// Ids with a live layer, in stable order.
    #[must_use]
    pub fn live_ids(&self) -> Vec<String> {
        self.reloader.live_plugin_ids()
    }

    /// The layer currently serving `plugin_id`.
    #[must_use]
    pub fn layer(&self, plugin_id: &str) -> Option<Arc<PluginLayer>> {
        self.reloader.layer(plugin_id)
    }

    /// Any published layer by its versioned name, including versions that are
    /// no longer live. This is how a caller reaches an old layer it still
    /// holds a name for.
    #[must_use]
    pub fn layer_by_name(&self, layer_name: &str) -> Option<Arc<PluginLayer>> {
        self.reloader.layer_by_name(layer_name)
    }

    /// Subscribes to publish notifications. The receiver starts at the latest
    /// event (or `None`); `has_changed` reports events sent after this call.
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<Option<RegistryEvent>> {
        self.events.subscribe()
    }

    /// The most recently published event, if any.
    #[must_use]
    pub fn latest_event(&self) -> Option<RegistryEvent> {
        self.events.borrow().clone()
    }

    /// One snapshot of the registry: live ids, published layer count and the
    /// latest event.
    #[must_use]
    pub fn status(&self) -> RegistryStatus {
        RegistryStatus {
            live_ids: self.live_ids(),
            published_layers: self.reloader.published_layer_count(),
            latest_event: self.latest_event(),
        }
    }

    /// Reloads one plugin and, when a layer was published, notifies
    /// subscribers.
    ///
    /// # Errors
    ///
    /// Returns [`ReloadError`] when the plugin cannot be reloaded; nothing is
    /// published in that case.
    pub fn reload(&self, plugin_id: &str) -> Result<RegistryEvent, ReloadError> {
        let outcome = self.reloader.reload(plugin_id)?;
        let event = RegistryEvent::from_outcome(plugin_id, outcome);
        self.publish(&event);
        Ok(event)
    }

    /// Reloads every discovered and live plugin, mapping each outcome and
    /// notifying subscribers after each publish.
    ///
    /// The watch channel keeps only the latest event; inspect the returned map
    /// for the per-plugin results.
    #[must_use]
    pub fn reload_all(&self) -> BTreeMap<String, Result<RegistryEvent, ReloadError>> {
        self.reloader
            .reload_all()
            .into_iter()
            .map(|(plugin_id, outcome)| {
                let event = outcome.map(|outcome| {
                    let event = RegistryEvent::from_outcome(&plugin_id, outcome);
                    self.publish(&event);
                    event
                });
                (plugin_id, event)
            })
            .collect()
    }

    fn publish(&self, event: &RegistryEvent) {
        if event.published() {
            self.events.send_replace(Some(event.clone()));
        }
    }
}

impl fmt::Debug for PluginRegistryHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PluginRegistryHandle")
            .field("live_ids", &self.live_ids())
            .field("latest_event", &self.latest_event())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use tempfile::tempdir;

    use super::*;
    use crate::plugin_reload::{FnPluginLoader, PluginLoader, PluginRegistration};
    use crate::{PhoenixPlugin, PluginManifest};
    use std::path::Path;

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

    fn write_plugin(root: &Path, id: &str, source: &str) {
        let directory = root.join(id);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join(crate::manifest::MANIFEST_FILE), source).unwrap();
    }

    fn load_plugin(plugin_id: &str, directory: &Path) -> Result<PluginRegistration, String> {
        let source = std::fs::read_to_string(directory.join(crate::manifest::MANIFEST_FILE))
            .map_err(|error| error.to_string())?;
        if source.contains("broken") {
            return Err("the plugin source does not compile".into());
        }
        let plugin: Arc<dyn PhoenixPlugin> = Arc::new(TestPlugin {
            manifest: PluginManifest::new(plugin_id, source.trim()),
        });
        Ok(PluginRegistration::new(plugin))
    }

    fn registry_handle(root: &Path) -> PluginRegistryHandle {
        let loader: Arc<dyn PluginLoader> = Arc::new(FnPluginLoader::new(load_plugin));
        PluginRegistryHandle::new(Arc::new(PluginReloader::new(root, loader)))
    }

    #[test]
    fn clones_share_one_reloader_and_its_layers() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let handle = registry_handle(root.path());
        let clone = handle.clone();

        assert!(Arc::ptr_eq(handle.reloader(), clone.reloader()));

        assert_eq!(
            clone.reload("acme.status").unwrap(),
            RegistryEvent::Added {
                plugin_id: "acme.status".into()
            }
        );
        let layer = handle.layer("acme.status").unwrap();
        assert!(Arc::ptr_eq(&layer, &clone.layer("acme.status").unwrap()));
        assert_eq!(handle.live_ids(), vec!["acme.status".to_string()]);
        assert_eq!(
            handle
                .layer_by_name(layer.layer_name())
                .unwrap()
                .fingerprint(),
            layer.fingerprint()
        );
    }

    #[test]
    fn a_reload_emits_from_and_to() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let handle = registry_handle(root.path());
        let mut events = handle.subscribe();
        assert!(!events.has_changed().unwrap());

        handle.reload("acme.status").unwrap();
        let added = events.borrow_and_update().clone().unwrap();
        assert_eq!(
            added,
            RegistryEvent::Added {
                plugin_id: "acme.status".into()
            }
        );
        let first = handle.layer("acme.status").unwrap();

        write_plugin(root.path(), "acme.status", "v2");
        handle.reload("acme.status").unwrap();
        let replaced = events.borrow_and_update().clone().unwrap();
        let RegistryEvent::Replaced {
            plugin_id,
            from,
            to,
        } = replaced
        else {
            panic!("a changed tree must emit a replacement");
        };
        assert_eq!(plugin_id, "acme.status");
        assert_eq!(from, first.fingerprint());
        let live = handle.layer("acme.status").unwrap();
        assert_eq!(to, live.fingerprint());
        assert_ne!(live.layer_name(), first.layer_name());
        assert_eq!(
            handle
                .layer_by_name(first.layer_name())
                .unwrap()
                .fingerprint(),
            first.fingerprint(),
            "the previous layer stays accessible"
        );
    }

    #[test]
    fn the_status_follows_publishes() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let handle = registry_handle(root.path());

        let before = handle.status();
        assert_eq!(before.live_ids.len(), 0);
        assert_eq!(before.published_layers, 0);
        assert_eq!(before.latest_event, None);

        handle.reload("acme.status").unwrap();
        let after = handle.status();
        assert_eq!(after.live_ids, vec!["acme.status".to_string()]);
        assert_eq!(after.published_layers, 1);
        assert_eq!(
            after.latest_event,
            Some(RegistryEvent::Added {
                plugin_id: "acme.status".into()
            })
        );

        // A replacement keeps one live id but publishes a second layer: the
        // count covers every published version, not just the live ones.
        write_plugin(root.path(), "acme.status", "v2");
        handle.reload("acme.status").unwrap();
        let replaced = handle.status();
        assert_eq!(replaced.live_ids, vec!["acme.status".to_string()]);
        assert_eq!(replaced.published_layers, 2);
        assert!(matches!(
            replaced.latest_event,
            Some(RegistryEvent::Replaced { .. })
        ));
    }

    #[test]
    fn a_failed_reload_emits_nothing_and_keeps_the_old_layer() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let handle = registry_handle(root.path());
        handle.reload("acme.status").unwrap();
        let previous = handle.layer("acme.status").unwrap();
        let events = handle.subscribe();

        write_plugin(root.path(), "acme.status", "broken");
        let error = handle.reload("acme.status").unwrap_err();

        assert!(matches!(
            error,
            ReloadError::Registration { plugin, .. } if plugin == "acme.status"
        ));
        assert!(!events.has_changed().unwrap());
        let live = handle.layer("acme.status").unwrap();
        assert!(Arc::ptr_eq(&previous, &live));
        assert_eq!(live.manifest().version, "v1");
    }

    #[test]
    fn an_unchanged_reload_emits_nothing() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "acme.status", "v1");
        let handle = registry_handle(root.path());
        handle.reload("acme.status").unwrap();
        let events = handle.subscribe();

        assert_eq!(
            handle.reload("acme.status").unwrap(),
            RegistryEvent::Unchanged {
                plugin_id: "acme.status".into()
            }
        );
        assert!(!events.has_changed().unwrap());
    }

    #[test]
    fn reload_all_maps_every_plugin_and_keeps_the_latest_event() {
        let root = tempdir().unwrap();
        write_plugin(root.path(), "alpha.plugin", "v1");
        write_plugin(root.path(), "beta.plugin", "v1");
        write_plugin(root.path(), "broken.plugin", "broken");
        let handle = registry_handle(root.path());

        let results = handle.reload_all();

        assert!(matches!(
            results["alpha.plugin"],
            Ok(RegistryEvent::Added { .. })
        ));
        assert!(matches!(
            results["beta.plugin"],
            Ok(RegistryEvent::Added { .. })
        ));
        assert!(matches!(
            results["broken.plugin"],
            Err(ReloadError::Registration { .. })
        ));
        assert_eq!(
            handle.latest_event(),
            Some(RegistryEvent::Added {
                plugin_id: "beta.plugin".into()
            }),
            "the watch channel keeps the latest publish"
        );
    }
}
