//! Structured log capture harness for tests.
//!
//! [`capture`] installs a single tracing [`Layer`] for the duration of one
//! closure and returns every event emitted on that thread while the closure
//! runs, in emission order. It exists so tests across the workspace can assert
//! on log contracts (level, target, message and structured fields) instead of
//! scraping formatted output.
//!
//! Production cost: this module is a normal `pub` module (so other crates'
//! test code can reach it through their dev-dependency on this crate), but
//! nothing is installed globally. The layer and its subscriber are only
//! constructed inside [`capture`]; when `capture` is never called there is no
//! subscriber, no allocation and no per-event work. Callers that never use it
//! pay nothing at runtime.
//!
//! Scope limits, by design:
//! - Only event fields are captured. Fields attached solely to a span are
//!   not merged into events; emit the field on the event itself if a test
//!   needs to assert on it.
//! - Capture is scoped to the calling thread for the duration of the closure
//!   (`tracing::subscriber::with_default`). Events emitted from other threads
//!   (for example a multi-threaded runtime hopping tasks between threads)
//!   are not seen. Nested `capture` calls shadow the outer capture for their
//!   own scope.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::Layer;

/// One tracing event captured by [`capture`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedEvent {
    /// Severity level of the event (`INFO`, `WARN`, ...).
    pub level: Level,
    /// Target of the event (defaults to the module path of the call site).
    pub target: String,
    /// Structured fields recorded on the event, excluding the message.
    /// Values are stringified: strings as-is, numbers/bools via `Display`,
    /// everything else via `Debug`.
    pub fields: BTreeMap<String, String>,
    /// The event message (the format string argument), or empty if the
    /// event carried no `message` field.
    pub message: String,
}

/// Runs `f` with a capturing tracing subscriber installed and returns the
/// events emitted on the current thread during `f`, in emission order.
///
/// ```
/// use phoenix_observability::capture;
///
/// // Events emitted inside the closure are returned in order, e.g.
/// // `tracing::info!(run_id = "r1", "hello")` yields one event with
/// // `fields["run_id"] == "r1"` and `message == "hello"`.
/// let events = capture(|| {});
/// assert!(events.is_empty());
/// ```
pub fn capture<F: FnOnce()>(f: F) -> Vec<CapturedEvent> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::registry().with(CaptureLayer(Arc::clone(&events)));
    tracing::subscriber::with_default(subscriber, f);
    let taken = std::mem::take(&mut *lock_events(&events));
    taken
}

fn lock_events(events: &Mutex<Vec<CapturedEvent>>) -> MutexGuard<'_, Vec<CapturedEvent>> {
    match events.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Collects event fields, splitting the `message` field out of the map.
struct EventVisitor {
    message: String,
    fields: BTreeMap<String, String>,
}

impl EventVisitor {
    fn new() -> Self {
        Self {
            message: String::new(),
            fields: BTreeMap::new(),
        }
    }

    fn record(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = value;
        } else {
            self.fields.insert(field.name().to_string(), value);
        }
    }
}

impl Visit for EventVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        // `format_args!` values (the usual message) render unquoted via
        // `Debug`; display (`%`) values arrive here too and also render
        // without extra quoting.
        self.record(field, format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.record(field, value.to_string());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.record(field, value.to_string());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.record(field, value.to_string());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.record(field, value.to_string());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.record(field, value.to_string());
    }
}

struct CaptureLayer(Arc<Mutex<Vec<CapturedEvent>>>);

impl<S: Subscriber> Layer<S> for CaptureLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: tracing_subscriber::layer::Context<'_, S>) {
        let mut visitor = EventVisitor::new();
        event.record(&mut visitor);
        let captured = CapturedEvent {
            level: *event.metadata().level(),
            target: event.metadata().target().to_string(),
            fields: visitor.fields,
            message: visitor.message,
        };
        lock_events(&self.0).push(captured);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_records_structured_fields() {
        let events = capture(|| tracing::info!(run_id = "r1", "hello"));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].fields["run_id"], "r1");
        assert_eq!(events[0].message, "hello");
        assert!(!events[0].fields.contains_key("message"));
    }

    #[test]
    fn level_and_target_are_recorded() {
        let events = capture(|| {
            tracing::info!(target: "phoenix.test.target", "at info");
            tracing::warn!(target: "phoenix.test.target", "at warn");
        });
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].level, Level::INFO);
        assert_eq!(events[0].target, "phoenix.test.target");
        assert_eq!(events[1].level, Level::WARN);
        assert_eq!(events[1].target, "phoenix.test.target");

        // Without an explicit target, the call-site module path is recorded.
        let events = capture(|| tracing::info!("default target"));
        assert_eq!(events[0].target, module_path!());
    }

    #[test]
    fn multiple_events_are_preserved_in_order() {
        let events = capture(|| {
            tracing::info!(seq = 1u64, "first");
            tracing::error!(seq = 2u64, "second");
            tracing::debug!(seq = 3u64, "third");
        });
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].message, "first");
        assert_eq!(events[1].message, "second");
        assert_eq!(events[2].message, "third");
        assert_eq!(events[0].level, Level::INFO);
        assert_eq!(events[1].level, Level::ERROR);
        assert_eq!(events[2].level, Level::DEBUG);
        assert_eq!(events[0].fields["seq"], "1");
        assert_eq!(events[1].fields["seq"], "2");
        assert_eq!(events[2].fields["seq"], "3");
    }

    #[test]
    fn non_string_values_do_not_panic_and_are_stringified() {
        let computed = vec![1, 2, 3];
        let events = capture(|| {
            tracing::info!(
                count = -42i64,
                ratio = 1.5f64,
                flag = true,
                items = ?computed,
                display = %7u64,
                "numbers and collections"
            );
        });
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].fields["count"], "-42");
        assert_eq!(events[0].fields["ratio"], "1.5");
        assert_eq!(events[0].fields["flag"], "true");
        assert_eq!(events[0].fields["items"], "[1, 2, 3]");
        assert_eq!(events[0].fields["display"], "7");
        assert_eq!(events[0].message, "numbers and collections");
    }

    #[test]
    fn capture_with_no_events_returns_empty() {
        let events = capture(|| {});
        assert_eq!(events.len(), 0);
    }
}
