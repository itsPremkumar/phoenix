use std::sync::Arc;
use std::time::Duration;

use crate::{
    EffectDisposer, EffectId, EffectJournal, EffectKind, EffectLimits, EventBus, EventLimits,
    PluginError, SeamRegistry, UnwindReport,
};

#[derive(Clone)]
pub struct PluginKernel {
    pub effects: Arc<EffectJournal>,
    pub events: Arc<EventBus>,
    pub seams: Arc<SeamRegistry>,
}

impl std::fmt::Debug for PluginKernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginKernel")
            .field("effects", &self.effects)
            .field("events", &self.events)
            .field("seams", &self.seams)
            .finish_non_exhaustive()
    }
}

impl Default for PluginKernel {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginKernel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            effects: Arc::new(EffectJournal::new()),
            events: Arc::new(EventBus::new()),
            seams: Arc::new(SeamRegistry::new()),
        }
    }

    /// # Errors
    ///
    /// Returns an error when the effect or event limits are invalid.
    pub fn with_limits(
        effect_limits: EffectLimits,
        event_limits: EventLimits,
    ) -> Result<Self, PluginError> {
        Ok(Self {
            effects: Arc::new(EffectJournal::with_limits(effect_limits)?),
            events: Arc::new(EventBus::with_limits(event_limits)?),
            seams: Arc::new(SeamRegistry::new()),
        })
    }

    /// # Errors
    ///
    /// Returns an error when the effect journal rejects the record.
    pub fn record(
        &self,
        plugin: &str,
        kind: EffectKind,
        label: impl Into<String>,
        disposer: Option<EffectDisposer>,
    ) -> Result<EffectId, PluginError> {
        self.effects.record(plugin, kind, label, disposer)
    }

    pub async fn release_plugin(&self, plugin: &str, budget: Duration) -> KernelRelease {
        let effects = self.effects.unwind_plugin(plugin, budget).await;
        let seams = self.seams.release_plugin(plugin);
        let listeners = self.events.unsubscribe_plugin(plugin);
        KernelRelease {
            plugin: plugin.to_owned(),
            effects,
            seams,
            listeners,
        }
    }
}

#[derive(Debug, Clone)]
pub struct KernelRelease {
    pub plugin: String,
    pub effects: UnwindReport,
    pub seams: Vec<String>,
    pub listeners: usize,
}

impl KernelRelease {
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.effects.is_clean()
    }

    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "{}; released {} seam role(s) and {} listener(s)",
            self.effects.summary(),
            self.seams.len(),
            self.listeners
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;

    use super::*;
    use crate::{Dispatch, EventHandler, Forward, PluginEvent, SeamDefinition};

    struct TurnEnded;

    impl PluginEvent for TurnEnded {
        const NAME: &'static str = "turn/end";
        const DISPATCH: Dispatch = Dispatch::Broadcast;
    }

    struct Listener {
        plugin: &'static str,
    }

    #[async_trait]
    impl EventHandler<TurnEnded> for Listener {
        fn plugin_id(&self) -> &str {
            self.plugin
        }

        async fn handle(
            &self,
            _event: &mut TurnEnded,
            _forward: &mut Forward,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn releasing_a_plugin_clears_effects_seams_and_listeners() {
        let kernel = PluginKernel::new();
        kernel
            .seams
            .define(SeamDefinition::new("verifier", 1, "check"))
            .unwrap();
        kernel.seams.provide("verifier", "demo.plugin").unwrap();
        kernel.seams.consume("verifier", "demo.plugin").unwrap();
        kernel
            .events
            .subscribe(Arc::new(Listener {
                plugin: "demo.plugin",
            }))
            .unwrap();
        kernel
            .record("demo.plugin", EffectKind::Tool, "a tool", None)
            .unwrap();

        assert_eq!(kernel.effects.len(), 1);
        assert_eq!(kernel.events.listener_count::<TurnEnded>(), 1);

        let release = kernel
            .release_plugin("demo.plugin", Duration::from_millis(500))
            .await;

        assert!(release.is_clean());
        assert_eq!(release.effects.disposed_count(), 1);
        assert_eq!(release.seams, vec!["verifier".to_owned()]);
        assert_eq!(release.listeners, 1);
        assert!(kernel.effects.is_empty());
        assert_eq!(kernel.events.listener_count::<TurnEnded>(), 0);
        assert!(kernel.seams.resolve("verifier").is_err());
    }

    #[tokio::test]
    async fn releasing_one_plugin_leaves_another_intact() {
        let kernel = PluginKernel::new();
        kernel
            .record("keeper", EffectKind::Service, "kept", None)
            .unwrap();
        kernel
            .record("leaver", EffectKind::Service, "leaving", None)
            .unwrap();

        let release = kernel
            .release_plugin("leaver", Duration::from_millis(500))
            .await;
        assert_eq!(release.effects.disposed_count(), 1);
        assert_eq!(kernel.effects.descriptors_of("keeper").len(), 1);
        assert_eq!(kernel.effects.descriptors_of("leaver").len(), 0);
    }
}
