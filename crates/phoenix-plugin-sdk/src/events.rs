//! Typed event seams contributed by plugins.
//!
//! DeepSeek Harness separates three dispatch kinds, and the distinction is load-bearing rather
//! than stylistic:
//!
//! * **Broadcast** — a fact happened; every listener observes it. One listener's failure cannot
//!   hide the fact from the others.
//! * **Waterfall** — a decision is in flight; listeners may rewrite it, and the chain continues
//!   only if the listener explicitly delegates. A listener that returns without delegating has
//!   *intercepted*, which is a decision the host reports rather than guesses at.
//! * **Serial** — ordered delivery with no delegation concept at all; used where interception
//!   would be meaningless.
//!
//! Everything here is bounded: listener count per event, event count, and a wall-clock budget
//! for one publish. A listener that panics, fails, or hangs is reported by plugin id; it never
//! takes the publishing plugin down with it.

use std::{
    any::{Any, TypeId},
    collections::BTreeMap,
    sync::{Arc, RwLock},
    time::Duration,
};

use async_trait::async_trait;
use futures_util::FutureExt;
use serde::Serialize;

use crate::PluginError;

/// Default ceiling on listeners for one event type.
pub const MAX_LISTENERS_PER_EVENT: usize = 128;
/// Default ceiling on distinct event types with listeners.
pub const MAX_EVENTS: usize = 256;
/// Default wall-clock budget for one publish.
pub const DEFAULT_PUBLISH_BUDGET: Duration = Duration::from_millis(2_000);

/// How an event reaches its listeners.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dispatch {
    /// Observe-only; every listener runs and failures are collected.
    Broadcast,
    /// Interceptable; the chain continues only when a listener delegates.
    Waterfall,
    /// Ordered delivery with no delegation concept.
    Serial,
}

/// An event type a plugin may observe.
///
/// `NAME` is the stable wire name used in diagnostics, so two types must not share one.
pub trait PluginEvent: Send + Sync + 'static {
    const NAME: &'static str;
    const DISPATCH: Dispatch;
}

/// Delegation control handed to a waterfall listener.
///
/// The default is "do not delegate": a listener has to state that the chain should continue.
/// This is what makes interception explicit instead of an accident of forgetting to call
/// something.
#[derive(Debug, Clone, Copy, Default)]
pub struct Forward {
    proceeded: bool,
}

impl Forward {
    pub const fn new() -> Self {
        Self { proceeded: false }
    }

    /// Let the next listener (or the host's own operation) see the event.
    pub fn proceed(&mut self) {
        self.proceeded = true;
    }

    pub const fn did_proceed(self) -> bool {
        self.proceeded
    }
}

#[async_trait]
pub trait EventHandler<E: PluginEvent>: Send + Sync {
    /// The contributing plugin. Attribution is required so unmount can remove exactly its
    /// listeners and so failures name an owner.
    fn plugin_id(&self) -> &str;

    /// Delivery order; ties are broken by plugin id so the sequence is deterministic.
    fn order(&self) -> i32 {
        0
    }

    async fn handle(&self, event: &mut E, forward: &mut Forward) -> Result<(), String>;
}

/// One listener as an operator sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListenerDescriptor {
    pub event: &'static str,
    pub plugin: String,
    pub order: i32,
}

/// One listener that failed or exceeded its budget during a publish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListenerFailure {
    pub plugin: String,
    pub event: &'static str,
    pub message: String,
}

/// What happened during one publish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PublishOutcome {
    pub event: &'static str,
    pub dispatch: Dispatch,
    /// Listeners that returned successfully. A listener that ran and failed is counted in
    /// `failures`, not here, so the two numbers always sum to the listeners reached.
    pub delivered: usize,
    /// True when the chain reached its end (or, for broadcast/serial, every listener ran).
    pub completed: bool,
    /// The plugin that stopped a waterfall by not delegating.
    pub intercepted_by: Option<String>,
    pub failures: Vec<ListenerFailure>,
}

impl PublishOutcome {
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty() && self.intercepted_by.is_none()
    }

    /// The effective decision: the host proceeds only when nothing intercepted and nothing
    /// failed. A failed listener is never treated as silent approval.
    pub fn may_proceed(&self) -> bool {
        self.completed && self.failures.is_empty() && self.intercepted_by.is_none()
    }
}

/// Host ceilings for the bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventLimits {
    pub max_listeners_per_event: usize,
    pub max_events: usize,
}

impl Default for EventLimits {
    fn default() -> Self {
        Self {
            max_listeners_per_event: MAX_LISTENERS_PER_EVENT,
            max_events: MAX_EVENTS,
        }
    }
}

impl EventLimits {
    fn validate(&self) -> Result<(), PluginError> {
        if !(1..=4096).contains(&self.max_listeners_per_event) || !(1..=4096).contains(&self.max_events) {
            return Err(PluginError::Kernel("invalid event bus limits".into()));
        }
        Ok(())
    }
}

struct Listener<E: PluginEvent> {
    plugin: String,
    order: i32,
    handler: Arc<dyn EventHandler<E>>,
}

// A derived `Clone` would require `E: Clone`, which no event type promises: the listener holds
// no `E`, only an erased handler and its attribution.
impl<E: PluginEvent> Clone for Listener<E> {
    fn clone(&self) -> Self {
        Self {
            plugin: self.plugin.clone(),
            order: self.order,
            handler: Arc::clone(&self.handler),
        }
    }
}

trait ListenerSet: Send + Sync {
    fn event_name(&self) -> &'static str;
    fn len(&self) -> usize;
    fn descriptors(&self) -> Vec<ListenerDescriptor>;
    fn with_removed_plugin(&self, plugin: &str) -> (Arc<dyn ListenerSet>, usize);
    fn as_any(&self) -> &dyn Any;
}

struct TypedListeners<E: PluginEvent> {
    listeners: Vec<Listener<E>>,
}

impl<E: PluginEvent> ListenerSet for TypedListeners<E> {
    fn event_name(&self) -> &'static str {
        E::NAME
    }

    fn len(&self) -> usize {
        self.listeners.len()
    }

    fn descriptors(&self) -> Vec<ListenerDescriptor> {
        self.listeners
            .iter()
            .map(|listener| ListenerDescriptor {
                event: E::NAME,
                plugin: listener.plugin.clone(),
                order: listener.order,
            })
            .collect()
    }

    fn with_removed_plugin(&self, plugin: &str) -> (Arc<dyn ListenerSet>, usize) {
        let before = self.listeners.len();
        let listeners: Vec<Listener<E>> = self
            .listeners
            .iter()
            .filter(|listener| listener.plugin != plugin)
            .cloned()
            .collect();
        let removed = before - listeners.len();
        (Arc::new(Self { listeners }), removed)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A host-owned registry of plugin-contributed listeners.
///
/// Subscribe and unmount are write operations; publish snapshots the listener list under a read
/// lock and then runs plugin code with no lock held.
pub struct EventBus {
    sets: RwLock<BTreeMap<TypeId, Arc<dyn ListenerSet>>>,
    limits: EventLimits,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self {
            sets: RwLock::new(BTreeMap::new()),
            limits: EventLimits::default(),
        }
    }

    pub fn with_limits(limits: EventLimits) -> Result<Self, PluginError> {
        limits.validate()?;
        Ok(Self {
            sets: RwLock::new(BTreeMap::new()),
            limits,
        })
    }

    /// Attach a listener. Duplicate plugin registrations are intentional and allowed: a plugin
    /// may observe several stages of the same event.
    pub fn subscribe<E: PluginEvent>(
        &self,
        handler: Arc<dyn EventHandler<E>>,
    ) -> Result<(), PluginError> {
        let plugin = handler.plugin_id().to_owned();
        if plugin.trim().is_empty() {
            return Err(PluginError::Kernel(
                "an event listener must name its contributing plugin".into(),
            ));
        }
        let order = handler.order();
        let mut sets = self
            .sets
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let key = TypeId::of::<E>();
        match sets.get(&key) {
            Some(existing) => {
                let typed = existing
                    .as_any()
                    .downcast_ref::<TypedListeners<E>>()
                    .ok_or_else(|| {
                        PluginError::Kernel(format!(
                            "event type id collision for `{}`",
                            E::NAME
                        ))
                    })?;
                if typed.listeners.len() >= self.limits.max_listeners_per_event {
                    return Err(PluginError::ResourceLimit {
                        plugin,
                        resource: "event listeners",
                    });
                }
                let mut listeners = typed.listeners.clone();
                listeners.push(Listener {
                    plugin,
                    order,
                    handler,
                });
                sets.insert(key, Arc::new(TypedListeners::<E> { listeners }));
            }
            None => {
                if sets.len() >= self.limits.max_events {
                    return Err(PluginError::ResourceLimit {
                        plugin,
                        resource: "subscribed event types",
                    });
                }
                sets.insert(
                    key,
                    Arc::new(TypedListeners::<E> {
                        listeners: vec![Listener {
                            plugin,
                            order,
                            handler,
                        }],
                    }),
                );
            }
        }
        Ok(())
    }

    /// Remove every listener contributed by one plugin. Called by the host on unmount.
    pub fn unsubscribe_plugin(&self, plugin: &str) -> usize {
        let mut removed = 0;
        let mut sets = self
            .sets
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let mut empty = Vec::new();
        for (key, set) in sets.iter_mut() {
            let (replacement, count) = set.with_removed_plugin(plugin);
            if count > 0 {
                removed += count;
                if replacement.len() == 0 {
                    empty.push(*key);
                } else {
                    *set = replacement;
                }
            }
        }
        for key in empty {
            sets.remove(&key);
        }
        removed
    }

    /// Publish one event to every listener of its type.
    ///
    /// The budget bounds the whole publish. A listener that exceeds it is reported as a failure
    /// and the publish stops: continuing after an unknown-latency listener would let one plugin
    /// extend an agent turn without limit.
    pub async fn publish<E: PluginEvent>(&self, event: &mut E, budget: Duration) -> PublishOutcome {
        let mut outcome = PublishOutcome {
            event: E::NAME,
            dispatch: E::DISPATCH,
            delivered: 0,
            completed: true,
            intercepted_by: None,
            failures: Vec::new(),
        };
        let listeners = self.snapshot::<E>();
        if listeners.is_empty() {
            return outcome;
        }
        let deadline = tokio::time::Instant::now() + budget;

        for listener in listeners {
            let mut forward = Forward::new();
            let outcome_result = tokio::time::timeout_at(
                deadline,
                std::panic::AssertUnwindSafe(listener.handler.handle(event, &mut forward))
                    .catch_unwind(),
            )
            .await;

            match outcome_result {
                Ok(Ok(Ok(()))) => {
                    outcome.delivered += 1;
                    // Only a waterfall can be stopped by a listener's silence.
                    if matches!(E::DISPATCH, Dispatch::Waterfall) && !forward.did_proceed() {
                        outcome.intercepted_by = Some(listener.plugin.clone());
                        outcome.completed = false;
                        break;
                    }
                }
                Ok(Ok(Err(message))) => {
                    outcome.failures.push(ListenerFailure {
                        plugin: listener.plugin.clone(),
                        event: E::NAME,
                        message,
                    });
                    // A failed waterfall stage cannot be skipped without changing the decision
                    // the host is about to make, so it stops the chain. Broadcast and serial
                    // delivery continue: the fact still reaches the remaining observers.
                    if matches!(E::DISPATCH, Dispatch::Waterfall) {
                        outcome.completed = false;
                        break;
                    }
                }
                Ok(Err(_)) => {
                    outcome.failures.push(ListenerFailure {
                        plugin: listener.plugin.clone(),
                        event: E::NAME,
                        message: "event listener panicked".into(),
                    });
                    if matches!(E::DISPATCH, Dispatch::Waterfall) {
                        outcome.completed = false;
                        break;
                    }
                }
                Err(_) => {
                    outcome.failures.push(ListenerFailure {
                        plugin: listener.plugin.clone(),
                        event: E::NAME,
                        message: format!(
                            "event listener exceeded the {} ms publish budget",
                            budget.as_millis()
                        ),
                    });
                    outcome.completed = false;
                    break;
                }
            }
        }
        outcome
    }

    /// Every listener, sorted by event name then plugin, for status endpoints.
    pub fn inventory(&self) -> Vec<ListenerDescriptor> {
        let sets = self.sets.read().unwrap_or_else(|error| error.into_inner());
        let mut all: Vec<ListenerDescriptor> =
            sets.values().flat_map(|set| set.descriptors()).collect();
        all.sort_by(|left, right| {
            left.event
                .cmp(right.event)
                .then_with(|| left.plugin.cmp(&right.plugin))
                .then_with(|| left.order.cmp(&right.order))
        });
        all
    }

    /// The number of listeners currently attached to one event type.
    pub fn listener_count<E: PluginEvent>(&self) -> usize {
        self.snapshot::<E>().len()
    }

    /// The event types that currently have listeners.
    pub fn event_names(&self) -> Vec<&'static str> {
        let sets = self.sets.read().unwrap_or_else(|error| error.into_inner());
        let mut names: Vec<&'static str> = sets.values().map(|set| set.event_name()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    fn snapshot<E: PluginEvent>(&self) -> Vec<Listener<E>> {
        let sets = self.sets.read().unwrap_or_else(|error| error.into_inner());
        let Some(set) = sets.get(&TypeId::of::<E>()) else {
            return Vec::new();
        };
        let mut listeners = set
            .as_any()
            .downcast_ref::<TypedListeners<E>>()
            .map(|typed| typed.listeners.clone())
            .unwrap_or_default();
        listeners.sort_by(|left, right| {
            left.order
                .cmp(&right.order)
                .then_with(|| left.plugin.cmp(&right.plugin))
        });
        listeners
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };

    use super::*;

    struct TurnDecision {
        steps: Vec<&'static str>,
    }

    impl PluginEvent for TurnDecision {
        const NAME: &'static str = "agent/pre-step";
        const DISPATCH: Dispatch = Dispatch::Waterfall;
    }

    struct TurnFinished {
        seen: Arc<AtomicUsize>,
    }

    impl PluginEvent for TurnFinished {
        const NAME: &'static str = "turn/end";
        const DISPATCH: Dispatch = Dispatch::Broadcast;
    }

    #[derive(Clone, Copy)]
    enum Behaviour {
        Delegate,
        Intercept,
        Fail,
        Panic,
        Slow,
    }

    struct Recorder {
        plugin: &'static str,
        order: i32,
        behaviour: Behaviour,
        log: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl EventHandler<TurnDecision> for Recorder {
        fn plugin_id(&self) -> &str {
            self.plugin
        }

        fn order(&self) -> i32 {
            self.order
        }

        async fn handle(
            &self,
            event: &mut TurnDecision,
            forward: &mut Forward,
        ) -> Result<(), String> {
            self.log.lock().unwrap().push(self.plugin.to_owned());
            match self.behaviour {
                Behaviour::Delegate => {
                    event.steps.push(self.plugin);
                    forward.proceed();
                    Ok(())
                }
                Behaviour::Intercept => {
                    event.steps.clear();
                    Ok(())
                }
                Behaviour::Fail => Err(format!("{} refused", self.plugin)),
                Behaviour::Panic => panic!("listener exploded"),
                Behaviour::Slow => {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    forward.proceed();
                    Ok(())
                }
            }
        }
    }

    struct Observer {
        plugin: &'static str,
        fail: bool,
    }

    #[async_trait]
    impl EventHandler<TurnFinished> for Observer {
        fn plugin_id(&self) -> &str {
            self.plugin
        }

        async fn handle(
            &self,
            event: &mut TurnFinished,
            _forward: &mut Forward,
        ) -> Result<(), String> {
            event.seen.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return Err("observer failed".into());
            }
            Ok(())
        }
    }

    fn recorder(
        plugin: &'static str,
        order: i32,
        behaviour: Behaviour,
        log: &Arc<Mutex<Vec<String>>>,
    ) -> Arc<dyn EventHandler<TurnDecision>> {
        Arc::new(Recorder {
            plugin,
            order,
            behaviour,
            log: log.clone(),
        })
    }

    #[tokio::test]
    async fn a_waterfall_runs_every_listener_that_delegates() {
        let bus = EventBus::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        bus.subscribe(recorder("b.plugin", 10, Behaviour::Delegate, &log))
            .unwrap();
        bus.subscribe(recorder("a.plugin", 0, Behaviour::Delegate, &log))
            .unwrap();

        let mut event = TurnDecision { steps: Vec::new() };
        let outcome = bus.publish(&mut event, DEFAULT_PUBLISH_BUDGET).await;

        assert!(outcome.is_clean());
        assert!(outcome.may_proceed());
        assert_eq!(outcome.delivered, 2);
        // Order is (order, plugin id), not registration order.
        assert_eq!(event.steps, vec!["a.plugin", "b.plugin"]);
    }

    #[tokio::test]
    async fn a_waterfall_listener_that_does_not_delegate_intercepts_the_chain() {
        let bus = EventBus::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        bus.subscribe(recorder("first", 0, Behaviour::Intercept, &log))
            .unwrap();
        bus.subscribe(recorder("never.runs", 10, Behaviour::Delegate, &log))
            .unwrap();

        let mut event = TurnDecision { steps: Vec::new() };
        let outcome = bus.publish(&mut event, DEFAULT_PUBLISH_BUDGET).await;

        assert_eq!(outcome.intercepted_by.as_deref(), Some("first"));
        assert!(!outcome.completed);
        assert!(!outcome.may_proceed());
        assert_eq!(outcome.delivered, 1);
        assert_eq!(*log.lock().unwrap(), vec!["first".to_owned()]);
    }

    #[tokio::test]
    async fn a_failed_waterfall_stage_stops_the_chain_and_is_not_treated_as_approval() {
        let bus = EventBus::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        bus.subscribe(recorder("refuser", 0, Behaviour::Fail, &log))
            .unwrap();
        bus.subscribe(recorder("after", 10, Behaviour::Delegate, &log))
            .unwrap();

        let mut event = TurnDecision { steps: Vec::new() };
        let outcome = bus.publish(&mut event, DEFAULT_PUBLISH_BUDGET).await;

        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(outcome.failures[0].plugin, "refuser");
        assert!(!outcome.may_proceed());
        assert_eq!(outcome.delivered, 0);
        assert!(!log.lock().unwrap().contains(&"after".to_owned()));
    }

    #[tokio::test]
    async fn a_panicking_waterfall_listener_is_reported_by_plugin() {
        let bus = EventBus::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        bus.subscribe(recorder("exploder", 0, Behaviour::Panic, &log))
            .unwrap();

        let mut event = TurnDecision { steps: Vec::new() };
        let outcome = bus.publish(&mut event, DEFAULT_PUBLISH_BUDGET).await;

        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(outcome.failures[0].plugin, "exploder");
        assert!(outcome.failures[0].message.contains("panicked"));
    }

    #[tokio::test]
    async fn a_slow_waterfall_listener_is_bounded_by_the_publish_budget() {
        let bus = EventBus::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        bus.subscribe(recorder("slow", 0, Behaviour::Slow, &log))
            .unwrap();

        let started = std::time::Instant::now();
        let mut event = TurnDecision { steps: Vec::new() };
        let outcome = bus.publish(&mut event, Duration::from_millis(50)).await;

        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(outcome.failures.len(), 1);
        assert!(outcome.failures[0].message.contains("budget"));
        assert!(!outcome.completed);
    }

    #[tokio::test]
    async fn a_broadcast_delivers_to_every_listener_despite_one_failing() {
        let bus = EventBus::new();
        let seen = Arc::new(AtomicUsize::new(0));
        bus.subscribe(Arc::new(Observer {
            plugin: "a.fails",
            fail: true,
        }) as Arc<dyn EventHandler<TurnFinished>>)
            .unwrap();
        bus.subscribe(Arc::new(Observer {
            plugin: "b.ok",
            fail: false,
        }) as Arc<dyn EventHandler<TurnFinished>>)
            .unwrap();

        let mut event = TurnFinished { seen: seen.clone() };
        let outcome = bus.publish(&mut event, DEFAULT_PUBLISH_BUDGET).await;

        // Both observers ran; one of them failed. `delivered` counts the successful return and
        // the failure is reported separately rather than hidden.
        assert_eq!(outcome.delivered, 1);
        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(outcome.failures[0].plugin, "a.fails");
        assert_eq!(seen.load(Ordering::SeqCst), 2);
        // A broadcast has no decision to approve, so a failed observer does not block the fact.
        assert!(outcome.completed);
    }

    #[test]
    fn unmounting_a_plugin_removes_only_its_listeners() {
        let bus = EventBus::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        bus.subscribe(recorder("leaver", 0, Behaviour::Delegate, &log))
            .unwrap();
        bus.subscribe(recorder("keeper", 0, Behaviour::Delegate, &log))
            .unwrap();
        let seen = Arc::new(AtomicUsize::new(0));
        bus.subscribe(Arc::new(Observer {
            plugin: "leaver",
            fail: false,
        }) as Arc<dyn EventHandler<TurnFinished>>)
            .unwrap();

        assert_eq!(bus.unsubscribe_plugin("leaver"), 2);
        assert_eq!(bus.listener_count::<TurnDecision>(), 1);
        assert_eq!(bus.listener_count::<TurnFinished>(), 0);
        // An emptied event type disappears from the inventory.
        assert_eq!(bus.event_names(), vec!["agent/pre-step"]);
        assert_eq!(bus.inventory().len(), 1);
        assert_eq!(bus.inventory()[0].plugin, "keeper");
        let _ = seen;
    }

    #[test]
    fn the_listener_limit_is_enforced_per_event() {
        let bus = EventBus::with_limits(EventLimits {
            max_listeners_per_event: 1,
            max_events: 4,
        })
        .unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        bus.subscribe(recorder("one", 0, Behaviour::Delegate, &log))
            .unwrap();
        let error = bus
            .subscribe(recorder("two", 0, Behaviour::Delegate, &log))
            .unwrap_err();
        assert!(matches!(
            error,
            PluginError::ResourceLimit {
                resource: "event listeners",
                ..
            }
        ));
    }

    #[test]
    fn an_unattributed_listener_is_refused() {
        let bus = EventBus::new();
        let log = Arc::new(Mutex::new(Vec::new()));
        assert!(bus
            .subscribe(recorder("", 0, Behaviour::Delegate, &log))
            .is_err());
    }
}
