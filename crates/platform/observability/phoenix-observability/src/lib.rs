//! Observability: structured logging, metrics, and an in-memory event fan-out.
//!
//! The event bus is the bridge between the execution engine and the UI/API: producers call
//! [`EventSink::emit`] and never block, consumers subscribe per-run for SSE streaming.
pub mod dashboard;

pub use dashboard::{
    cache_efficiency, classify, CategoryUsage, DailyUsage, ModelUsage, SessionCategory,
    SessionClassification, UsageDashboard, UsagePeriod,
};

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub mod metrics;
pub mod otlp;

pub use otlp::{ExportRecord, Exporter};

pub use metrics::{names, Metrics, MetricsSnapshot};

use phoenix_core::{EventSink, PhoenixEvent, RunId};

/// Initialise structured logging. Idempotent: a second call is a no-op, which keeps tests that
/// build several runtimes from panicking on a double `init()`.
pub fn init_tracing(level: &str, format: &str) {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stdout);
    let _ = match format {
        "json" => builder.json().try_init(),
        _ => builder.compact().try_init(),
    };
}

/// Broadcast + bounded-history event bus.
pub struct EventBus {
    tx: tokio::sync::broadcast::Sender<PhoenixEvent>,
    history: Mutex<VecDeque<PhoenixEvent>>,
    capacity: usize,
    metrics: Arc<Metrics>,
}

impl std::fmt::Debug for EventBus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventBus")
            .field("capacity", &self.capacity)
            .finish()
    }
}

impl EventBus {
    pub fn new(capacity: usize, metrics: Arc<Metrics>) -> Self {
        let (tx, _rx) = tokio::sync::broadcast::channel(capacity.max(1));
        Self {
            tx,
            history: Mutex::new(VecDeque::with_capacity(capacity.min(1024))),
            capacity: capacity.max(1),
            metrics,
        }
    }

    /// Subscribe to live events.
    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<PhoenixEvent> {
        self.tx.subscribe()
    }

    /// Bounded snapshot of recent events, optionally filtered, oldest first.
    pub fn history(&self, run_id: Option<RunId>, limit: usize) -> Vec<PhoenixEvent> {
        let guard = self.history_lock();
        guard
            .iter()
            .filter(|e| run_id.is_none() || e.run_id == run_id)
            .rev()
            .take(limit)
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    fn history_lock(&self) -> std::sync::MutexGuard<'_, VecDeque<PhoenixEvent>> {
        match self.history.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn push(&self, event: PhoenixEvent) {
        {
            let mut history = self.history_lock();
            if history.len() >= self.capacity {
                history.pop_front();
            }
            history.push_back(event.clone());
        }
        self.metrics.incr_by_1(names::EVENTS_EMITTED);
        // "No subscribers" is not an error: UI clients attach and detach freely.
        let _ = self.tx.send(event);
    }

    pub fn emit(&self, event: PhoenixEvent) {
        self.push(event);
    }
}

impl EventSink for EventBus {
    fn emit(&self, event: PhoenixEvent) {
        self.push(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::{EventKind, Severity};

    fn bus() -> EventBus {
        EventBus::new(8, Arc::new(Metrics::new()))
    }

    #[test]
    fn events_are_buffered_with_a_cap() {
        let bus = bus();
        for i in 0..20 {
            bus.emit(PhoenixEvent::new(
                EventKind::Log,
                Severity::Info,
                format!("event {i}"),
            ));
        }
        let history = bus.history(None, 100);
        assert_eq!(history.len(), 8);
        assert_eq!(history.last().unwrap().message, "event 19");
        assert_eq!(history.first().unwrap().message, "event 12");
    }

    #[test]
    fn subscribers_receive_events() {
        let bus = bus();
        let mut rx = bus.subscribe();
        bus.emit(PhoenixEvent::new(EventKind::Log, Severity::Info, "hello"));
        let received = rx.try_recv().unwrap();
        assert_eq!(received.message, "hello");
    }

    #[test]
    fn history_can_be_filtered_by_run() {
        let bus = bus();
        let a = RunId::new();
        let b = RunId::new();
        bus.emit(PhoenixEvent::new(EventKind::Log, Severity::Info, "a1").with_run(a));
        bus.emit(PhoenixEvent::new(EventKind::Log, Severity::Info, "b1").with_run(b));
        let filtered = bus.history(Some(a), 10);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].message, "a1");
    }

    #[test]
    fn metrics_count_emitted_events() {
        let bus = bus();
        bus.emit(PhoenixEvent::new(EventKind::Log, Severity::Info, "x"));
        assert_eq!(bus.metrics.counter_get(names::EVENTS_EMITTED), 1);
    }
}
