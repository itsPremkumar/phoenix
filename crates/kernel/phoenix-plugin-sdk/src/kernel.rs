//! The plugin kernel: the three seams every plugin contribution goes through.
//!
//! A plugin does not touch a registry directly. It records a **reversible effect**, subscribes
//! to a **typed event**, or takes a **capability seam** role. Unmount runs all three so a plugin
//! that forgets to clean up still cannot leave listeners, seam bindings, or disposers behind.
//!
//! The kernel owns no database, no network client and no process launcher. It is bookkeeping
//! and dispatch only, which is why a linked plugin can be given it without widening authority.

use std::sync::Arc;
use std::time::Duration;

use crate::{
    EffectDisposer, EffectId, EffectJournal, EffectKind, EffectLimits, EventBus, EventLimits,
    PluginError, SeamRegistry, UnwindReport,
};

/// Handle to the host's effect journal, event bus and seam registry.
#[derive(Clone)]
pub struct PluginKernel {
    pub effects: Arc<EffectJournal>,
    pub events: Arc<EventBus>,
    pub seams: Arc<SeamRegistry>,
}

impl Default for PluginKernel {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginKernel {
    pub fn new() -> Self {
        Self {
            effects: Arc::new(EffectJournal::new()),
            events: Arc::new(EventBus::new()),
            seams: Arc::new(SeamRegistry::new()),
        }
    }

    /// Build a kernel whose bookkeeping ceilings are explicit.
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

    /// Record one reversible registration.
    pub fn record(
        &self,
        plugin: &str,
        kind: EffectKind,
        label: impl Into<String>,
        disposer: Option<EffectDisposer>,
    ) -> Result<EffectId, PluginError> {
        self.effects.record(plugin, kind, label, disposer)
    }

    /// Release every role and registration one plugin holds.
    ///
    /// Effects run first: their disposers may still need the seam binding or listener they are
    /// reversing to be visible. Seam roles are released next, then listeners, which are pure
    /// bookkeeping and need no disposer.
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

/// The complete outcome of releasing one plugin from the kernel.
#[derive(Debug, Clone)]
pub struct KernelRelease {
    pub plugin: String,
    pub effects: UnwindReport,
    /// Seams whose provider or consumer role was removed.
    pub seams: Vec<String>,
    /// Event listeners removed.
    pub listeners: usize,
}

impl KernelRelease {
    /// True when no effect failed to dispose and nothing was left behind.
    pub fn is_clean(&self) -> bool {
        self.effects.is_clean()
    }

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
