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

pub const MAX_LISTENERS_PER_EVENT: usize = 128;
pub const MAX_EVENTS: usize = 256;
pub const DEFAULT_PUBLISH_BUDGET: Duration = Duration::from_millis(2_000);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dispatch {
    Broadcast,
    Waterfall,
    Serial,
}

pub trait PluginEvent: Send + Sync + 'static {
    const NAME: &'static str;
    const DISPATCH: Dispatch;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Forward {
    proceeded: bool,
}

impl Forward {
    #[must_use]
    pub const fn new() -> Self {
        Self { proceeded: false }
    }

    pub fn proceed(&mut self) {
        self.proceeded = true;
    }

    #[must_use]
    pub const fn did_proceed(self) -> bool {
        self.proceeded
    }
}

#[async_trait]
pub trait EventHandler<E: PluginEvent>: Send + Sync {
    fn plugin_id(&self) -> &str;

    fn order(&self) -> i32 {
        0
    }

    async fn handle(&self, event: &mut E, forward: &mut Forward) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListenerDescriptor {
    pub event: &'static str,
    pub plugin: String,
    pub order: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListenerFailure {
    pub plugin: String,
    pub event: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PublishOutcome {
    pub event: &'static str,
    pub dispatch: Dispatch,
    pub delivered: usize,
    pub completed: bool,
    pub intercepted_by: Option<String>,
    pub failures: Vec<ListenerFailure>,
}

impl PublishOutcome {
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty() && self.intercepted_by.is_none()
    }

    #[must_use]
    pub fn may_proceed(&self) -> bool {
        self.completed && self.failures.is_empty() && self.intercepted_by.is_none()
    }
}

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
        if !(1..=4096).contains(&self.max_listeners_per_event)
            || !(1..=4096).contains(&self.max_events)
        {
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

pub struct EventBus {
    sets: RwLock<BTreeMap<TypeId, Arc<dyn ListenerSet>>>,
    limits: EventLimits,
}

impl std::fmt::Debug for EventBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventBus")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    #[must_use]
    pub fn new() -> Self {
        Self {
            sets: RwLock::new(BTreeMap::new()),
            limits: EventLimits::default(),
        }
    }

    /// # Errors
    ///
    /// Returns an error when the event limits are invalid.
    pub fn with_limits(limits: EventLimits) -> Result<Self, PluginError> {
        limits.validate()?;
        Ok(Self {
            sets: RwLock::new(BTreeMap::new()),
            limits,
        })
    }

    /// # Errors
    ///
    /// Returns an error when the listener names no plugin, the event limits
    /// are reached, or the event type id collides.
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
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = TypeId::of::<E>();
        if let Some(existing) = sets.get(&key) {
            let typed = existing
                .as_any()
                .downcast_ref::<TypedListeners<E>>()
                .ok_or_else(|| {
                    PluginError::Kernel(format!("event type id collision for `{}`", E::NAME))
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
        } else {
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
        Ok(())
    }

    pub fn unsubscribe_plugin(&self, plugin: &str) -> usize {
        let mut removed = 0;
        let mut sets = self
            .sets
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    pub fn inventory(&self) -> Vec<ListenerDescriptor> {
        let sets = self
            .sets
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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

    pub fn listener_count<E: PluginEvent>(&self) -> usize {
        self.snapshot::<E>().len()
    }

    pub fn event_names(&self) -> Vec<&'static str> {
        let sets = self
            .sets
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut names: Vec<&'static str> = sets.values().map(|set| set.event_name()).collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    fn snapshot<E: PluginEvent>(&self) -> Vec<Listener<E>> {
        let sets = self
            .sets
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let failing: Arc<dyn EventHandler<TurnFinished>> = Arc::new(Observer {
            plugin: "a.fails",
            fail: true,
        });
        bus.subscribe(failing).unwrap();
        let succeeding: Arc<dyn EventHandler<TurnFinished>> = Arc::new(Observer {
            plugin: "b.ok",
            fail: false,
        });
        bus.subscribe(succeeding).unwrap();

        let mut event = TurnFinished { seen: seen.clone() };
        let outcome = bus.publish(&mut event, DEFAULT_PUBLISH_BUDGET).await;

        assert_eq!(outcome.delivered, 1);
        assert_eq!(outcome.failures.len(), 1);
        assert_eq!(outcome.failures[0].plugin, "a.fails");
        assert_eq!(seen.load(Ordering::SeqCst), 2);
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
        let observer: Arc<dyn EventHandler<TurnFinished>> = Arc::new(Observer {
            plugin: "leaver",
            fail: false,
        });
        bus.subscribe(observer).unwrap();

        assert_eq!(bus.unsubscribe_plugin("leaver"), 2);
        assert_eq!(bus.listener_count::<TurnDecision>(), 1);
        assert_eq!(bus.listener_count::<TurnFinished>(), 0);
        assert_eq!(bus.event_names(), vec!["agent/pre-step"]);
        assert_eq!(bus.inventory().len(), 1);
        assert_eq!(bus.inventory()[0].plugin, "keeper");
        drop(seen);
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
