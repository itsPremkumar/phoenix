//! Reversible registration effects.
//!
//! A plugin does not merely *register* things. Every registration is an effect: a service, a
//! tool, an event listener, a seam provider. When the plugin unloads, each of those must be
//! undone, in the reverse order it was created, whether or not the plugin's own `deactivate`
//! is correct.
//!
//! This module owns that bookkeeping. It is deliberately independent of any registry: an effect
//! carries its own disposer, so the journal can unwind a registration whose owning subsystem has
//! already been changed or replaced. Unwinding is bounded, panic-isolated and reported per
//! effect, because a plugin that fails to release a resource is a fact the operator must see,
//! not a reason to keep running with a half-torn-down composition.

use std::{
    fmt,
    future::Future,
    pin::Pin,
    sync::Mutex,
    time::Duration,
};

use futures_util::FutureExt;
use serde::Serialize;

use crate::PluginError;

/// A host-owned disposer for one registration. Creating it does no work; awaiting it does.
pub type EffectDisposer = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'static>>;

type DisposerFn = Box<dyn FnOnce() -> Option<EffectDisposer> + Send + 'static>;

/// Ceiling on the effects one plugin may hold at once.
pub const MAX_EFFECTS_PER_PLUGIN: usize = 1024;
/// Ceiling on the effects the whole host may hold at once.
pub const MAX_EFFECTS_TOTAL: usize = 16_384;
/// Default wall-clock budget for unwinding one plugin's effects.
pub const DEFAULT_UNWIND_BUDGET: Duration = Duration::from_secs(5);
/// Longest effect label retained in inventory and reports.
const MAX_LABEL_CHARS: usize = 200;

/// Identity of one recorded effect. Stable for the lifetime of the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct EffectId(u64);

impl EffectId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for EffectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "effect-{}", self.0)
    }
}

/// What a plugin registered. Inventory only: the kind never grants authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    Service,
    Tool,
    EventListener,
    SeamProvider,
    SeamConsumer,
    Command,
    Route,
    Task,
    Cleanup,
    Custom,
}

impl EffectKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Service => "service",
            Self::Tool => "tool",
            Self::EventListener => "event_listener",
            Self::SeamProvider => "seam_provider",
            Self::SeamConsumer => "seam_consumer",
            Self::Command => "command",
            Self::Route => "route",
            Self::Task => "task",
            Self::Cleanup => "cleanup",
            Self::Custom => "custom",
        }
    }
}

/// One effect as an operator sees it: attributed, typed, and labelled by its author.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectDescriptor {
    pub id: EffectId,
    pub plugin: String,
    pub kind: EffectKind,
    pub label: String,
}

/// One effect that could not be undone, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectFailure {
    pub effect: EffectDescriptor,
    pub message: String,
}

/// The result of unwinding one plugin, or every plugin.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct UnwindReport {
    /// The plugin that was unwound; `None` for a whole-host unwind.
    pub plugin: Option<String>,
    /// Effects released, in the order they were released (reverse registration order).
    pub disposed: Vec<EffectDescriptor>,
    /// Effects whose disposer failed, panicked, or exceeded the budget.
    pub failures: Vec<EffectFailure>,
}

impl UnwindReport {
    /// True when every effect the journal held for this scope was released cleanly.
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }

    pub fn disposed_count(&self) -> usize {
        self.disposed.len()
    }

    /// A single operator-facing line, suitable for a shutdown diagnostic.
    pub fn summary(&self) -> String {
        let scope = self.plugin.as_deref().unwrap_or("all plugins");
        if self.failures.is_empty() {
            format!("released {} effect(s) for {scope}", self.disposed.len())
        } else {
            format!(
                "released {} effect(s) for {scope}; {} could not be released",
                self.disposed.len(),
                self.failures.len()
            )
        }
    }
}

/// Host ceilings for the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectLimits {
    pub per_plugin: usize,
    pub total: usize,
}

impl Default for EffectLimits {
    fn default() -> Self {
        Self {
            per_plugin: MAX_EFFECTS_PER_PLUGIN,
            total: MAX_EFFECTS_TOTAL,
        }
    }
}

impl EffectLimits {
    fn validate(&self) -> Result<(), PluginError> {
        if !(1..=MAX_EFFECTS_TOTAL).contains(&self.per_plugin) || !(1..=MAX_EFFECTS_TOTAL).contains(&self.total) {
            return Err(PluginError::InvalidManifest(
                "invalid reversible-effect limits".into(),
            ));
        }
        Ok(())
    }
}

struct Entry {
    descriptor: EffectDescriptor,
    disposer: DisposerFn,
}

struct State {
    next_id: u64,
    entries: Vec<Entry>,
}

/// A host-owned journal of every reversible registration made through it.
///
/// The journal never runs plugin code while holding its lock. Entries are removed before their
/// disposers run, so a disposer that records a new effect cannot corrupt the unwind it is part
/// of.
pub struct EffectJournal {
    state: Mutex<State>,
    limits: EffectLimits,
}

impl Default for EffectJournal {
    fn default() -> Self {
        Self::new()
    }
}

impl EffectJournal {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                next_id: 1,
                entries: Vec::new(),
            }),
            limits: EffectLimits::default(),
        }
    }

    pub fn with_limits(limits: EffectLimits) -> Result<Self, PluginError> {
        limits.validate()?;
        Ok(Self {
            state: Mutex::new(State {
                next_id: 1,
                entries: Vec::new(),
            }),
            limits,
        })
    }

    pub fn limits(&self) -> EffectLimits {
        self.limits
    }

    /// Record one registration and the disposer that reverses it.
    ///
    /// `disposer` is optional: a registration whose reversal is the host's own concern (for
    /// example a service the host removes by owner) is still inventoried, so status reports do
    /// not undercount what the plugin contributed.
    pub fn record(
        &self,
        plugin: &str,
        kind: EffectKind,
        label: impl Into<String>,
        disposer: Option<EffectDisposer>,
    ) -> Result<EffectId, PluginError> {
        if plugin.trim().is_empty() {
            return Err(PluginError::InvalidManifest(
                "an effect must be attributed to a plugin".into(),
            ));
        }
        let mut label = label.into();
        if label.trim().is_empty() {
            label = format!("{} registration", kind.as_str());
        }
        if label.chars().count() > MAX_LABEL_CHARS {
            return Err(PluginError::InvalidManifest(format!(
                "effect label for `{plugin}` is longer than {MAX_LABEL_CHARS} characters"
            )));
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let held_by_plugin = state
            .entries
            .iter()
            .filter(|entry| entry.descriptor.plugin == plugin)
            .count();
        if held_by_plugin >= self.limits.per_plugin {
            return Err(PluginError::ResourceLimit {
                plugin: plugin.to_owned(),
                resource: "reversible effects",
            });
        }
        if state.entries.len() >= self.limits.total {
            return Err(PluginError::ResourceLimit {
                plugin: plugin.to_owned(),
                resource: "reversible effects",
            });
        }
        let id = EffectId(state.next_id);
        state.next_id += 1;
        let descriptor = EffectDescriptor {
            id,
            plugin: plugin.to_owned(),
            kind,
            label,
        };
        let disposer: DisposerFn = match disposer {
            Some(disposer) => Box::new(move || Some(disposer)),
            None => Box::new(|| None),
        };
        state.entries.push(Entry {
            descriptor: descriptor.clone(),
            disposer,
        });
        Ok(id)
    }

    /// Every recorded effect, in registration order.
    pub fn descriptors(&self) -> Vec<EffectDescriptor> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .iter()
            .map(|entry| entry.descriptor.clone())
            .collect()
    }

    /// The effects one plugin currently holds, in registration order.
    pub fn descriptors_of(&self, plugin: &str) -> Vec<EffectDescriptor> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .iter()
            .filter(|entry| entry.descriptor.plugin == plugin)
            .map(|entry| entry.descriptor.clone())
            .collect()
    }

    /// The number of effects currently held for every plugin together.
    pub fn len(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entries
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Release one plugin's effects in reverse registration order.
    ///
    /// The budget bounds the whole unwind, not each disposer: a plugin cannot extend shutdown
    /// by installing many slow disposers. Effects left unrun when the budget expires are
    /// reported as failures, never silently dropped.
    pub async fn unwind_plugin(&self, plugin: &str, budget: Duration) -> UnwindReport {
        let drained = self.drain(|entry| entry.descriptor.plugin == plugin);
        let mut report = UnwindReport {
            plugin: Some(plugin.to_owned()),
            ..Default::default()
        };
        run_disposers(drained, budget, &mut report).await;
        report
    }

    /// Release every recorded effect, newest first.
    pub async fn unwind_all(&self, budget: Duration) -> UnwindReport {
        let drained = self.drain(|_| true);
        let mut report = UnwindReport::default();
        run_disposers(drained, budget, &mut report).await;
        report
    }

    /// Drop a plugin's entries without running their disposers.
    ///
    /// Only for a host that is already gone: process exit, or a discarded context whose
    /// resources the operating system reclaims. Relying on this during a normal unload would
    /// leak whatever the disposers were meant to release.
    pub fn forget_plugin(&self, plugin: &str) -> usize {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let before = state.entries.len();
        state
            .entries
            .retain(|entry| entry.descriptor.plugin != plugin);
        before - state.entries.len()
    }

    fn drain(&self, predicate: impl Fn(&Entry) -> bool) -> Vec<Entry> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut drained = Vec::new();
        let mut kept = Vec::with_capacity(state.entries.len());
        for entry in state.entries.drain(..) {
            if predicate(&entry) {
                drained.push(entry);
            } else {
                kept.push(entry);
            }
        }
        state.entries = kept;
        // Reverse registration order: later effects may depend on earlier ones.
        drained.reverse();
        drained
    }
}

async fn run_disposers(drained: Vec<Entry>, budget: Duration, report: &mut UnwindReport) {
    if drained.is_empty() {
        return;
    }
    let deadline = tokio::time::Instant::now() + budget;
    for entry in drained {
        let descriptor = entry.descriptor.clone();
        let Some(disposer) = (entry.disposer)() else {
            report.disposed.push(descriptor);
            continue;
        };
        let outcome = match tokio::time::timeout_at(
            deadline,
            std::panic::AssertUnwindSafe(disposer).catch_unwind(),
        )
        .await
        {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(message))) => Err(message),
            Ok(Err(_)) => Err("effect disposer panicked".to_owned()),
            Err(_) => Err("effect disposer exceeded the unwind budget".to_owned()),
        };
        match outcome {
            Ok(()) => report.disposed.push(descriptor),
            Err(message) => report.failures.push(EffectFailure {
                effect: descriptor,
                message,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use super::*;

    fn disposer(log: Arc<Mutex<Vec<String>>>, name: &'static str) -> EffectDisposer {
        Box::pin(async move {
            log.lock().unwrap().push(name.to_owned());
            Ok(())
        })
    }

    #[tokio::test]
    async fn effects_unwind_in_reverse_registration_order() {
        let journal = EffectJournal::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        for name in ["first", "second", "third"] {
            journal
                .record(
                    "demo.plugin",
                    EffectKind::Service,
                    name,
                    Some(disposer(log.clone(), name)),
                )
                .unwrap();
        }
        let report = journal
            .unwind_plugin("demo.plugin", DEFAULT_UNWIND_BUDGET)
            .await;
        assert!(report.is_clean());
        assert_eq!(report.disposed_count(), 3);
        assert_eq!(
            *log.lock().unwrap(),
            vec!["third".to_owned(), "second".to_owned(), "first".to_owned()]
        );
        assert!(journal.is_empty());
    }

    #[tokio::test]
    async fn unwinding_one_plugin_leaves_another_plugins_effects() {
        let journal = EffectJournal::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        journal
            .record(
                "keeper",
                EffectKind::Tool,
                "keep",
                Some(disposer(log.clone(), "keep")),
            )
            .unwrap();
        journal
            .record(
                "leaver",
                EffectKind::Tool,
                "leave",
                Some(disposer(log.clone(), "leave")),
            )
            .unwrap();

        let report = journal.unwind_plugin("leaver", DEFAULT_UNWIND_BUDGET).await;
        assert!(report.is_clean());
        assert_eq!(*log.lock().unwrap(), vec!["leave".to_owned()]);
        assert_eq!(journal.len(), 1);
        assert_eq!(journal.descriptors()[0].plugin, "keeper");
    }

    #[tokio::test]
    async fn a_panicking_disposer_is_reported_and_does_not_stop_the_unwind() {
        let journal = EffectJournal::new();
        journal
            .record(
                "demo",
                EffectKind::Route,
                "panics",
                Some(Box::pin(async { panic!("disposer exploded") })),
            )
            .unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        journal
            .record(
                "demo",
                EffectKind::Route,
                "survives",
                Some(disposer(log.clone(), "survives")),
            )
            .unwrap();

        let report = journal.unwind_plugin("demo", DEFAULT_UNWIND_BUDGET).await;
        assert_eq!(report.failures.len(), 1);
        assert_eq!(report.failures[0].effect.label, "panics");
        assert!(report.failures[0].message.contains("panicked"));
        assert_eq!(*log.lock().unwrap(), vec!["survives".to_owned()]);
        assert!(!report.is_clean());
    }

    #[tokio::test]
    async fn a_hanging_disposer_is_bounded_by_the_whole_unwind_budget() {
        let journal = EffectJournal::new();
        journal
            .record(
                "slow",
                EffectKind::Task,
                "hangs",
                Some(Box::pin(async {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    Ok(())
                })),
            )
            .unwrap();

        let started = std::time::Instant::now();
        let report = journal
            .unwind_plugin("slow", Duration::from_millis(50))
            .await;
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(report.failures.len(), 1);
        assert!(report.failures[0].message.contains("budget"));
    }

    #[test]
    fn the_per_plugin_limit_is_enforced() {
        let journal = EffectJournal::with_limits(EffectLimits {
            per_plugin: 1,
            total: 8,
        })
        .unwrap();
        journal
            .record("demo", EffectKind::Service, "one", None)
            .unwrap();
        let error = journal
            .record("demo", EffectKind::Service, "two", None)
            .unwrap_err();
        assert!(matches!(
            error,
            PluginError::ResourceLimit {
                resource: "reversible effects",
                ..
            }
        ));
        // A different plugin still has room.
        journal
            .record("other", EffectKind::Service, "one", None)
            .unwrap();
    }

    #[tokio::test]
    async fn an_effect_recorded_during_unwind_survives_the_unwind() {
        let journal = Arc::new(EffectJournal::new());
        let inner = journal.clone();
        journal
            .record(
                "demo",
                EffectKind::Cleanup,
                "re-registers",
                Some(Box::pin(async move {
                    inner
                        .record("demo", EffectKind::Cleanup, "replacement", None)
                        .unwrap();
                    Ok(())
                })),
            )
            .unwrap();

        let report = journal.unwind_plugin("demo", DEFAULT_UNWIND_BUDGET).await;
        assert!(report.is_clean());
        assert_eq!(journal.descriptors().len(), 1);
        assert_eq!(journal.descriptors()[0].label, "replacement");
    }

    #[tokio::test]
    async fn a_second_unwind_has_nothing_left_to_release() {
        let journal = EffectJournal::new();
        journal
            .record("demo", EffectKind::Tool, "tool", None)
            .unwrap();
        let first = journal.unwind_plugin("demo", DEFAULT_UNWIND_BUDGET).await;
        assert_eq!(first.disposed_count(), 1);
        let second = journal.unwind_plugin("demo", DEFAULT_UNWIND_BUDGET).await;
        assert_eq!(second.disposed_count(), 0);
        assert!(second.is_clean());
    }

    #[test]
    fn effects_are_attributed_and_counted_per_plugin() {
        let journal = EffectJournal::new();
        let counter = Arc::new(AtomicUsize::new(0));
        let counted = counter.clone();
        journal
            .record(
                "alpha",
                EffectKind::EventListener,
                "on turn",
                Some(Box::pin(async move {
                    counted.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                })),
            )
            .unwrap();
        journal
            .record("beta", EffectKind::SeamProvider, "verifier", None)
            .unwrap();
        assert_eq!(journal.descriptors_of("alpha").len(), 1);
        assert_eq!(journal.descriptors_of("beta").len(), 1);
        assert_eq!(journal.len(), 2);
        assert_eq!(counter.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn an_unattributed_effect_is_refused() {
        let journal = EffectJournal::new();
        assert!(journal.record("", EffectKind::Tool, "x", None).is_err());
        assert!(journal.record("demo", EffectKind::Tool, "x".repeat(500), None).is_err());
    }
}
