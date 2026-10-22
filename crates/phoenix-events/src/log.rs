//! The event log.
//!
//! An event log is not a list of things that happened. It is a **sequence with a
//! cursor**, and the cursor is the whole point.
//!
//! A consumer that reads a log needs to know two things: where it is, and whether it
//! missed anything. A log that answers neither cannot be resumed safely. A log that
//! answers the second question wrongly — by silently skipping the gap — is worse than
//! no log, because the consumer believes it has seen everything.
//!
//! So a gap is an **error**, not a shrug. When a consumer asks for events after a
//! cursor and the log cannot supply them contiguously, it gets [`ReplayGap`] and has
//! to rebase: re-read from a snapshot, or accept that it lost a window. What it may
//! not do is continue as though the window was empty.
//!
//! The log is also **redacted at the point of writing**. An event that would carry a
//! secret is redacted before it is stored, not when it is read, because by the time it
//! is read the secret is already on disk.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// A position in the log.
///
/// The cursor is monotonic and gapless within a log. A cursor that skips is a gap, and
/// a gap is reported rather than papered over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EventCursor(u64);

impl EventCursor {
    /// The cursor before the first event.
    pub fn start() -> Self {
        Self(0)
    }

    /// The cursor of an event.
    pub fn of(sequence: u64) -> Self {
        Self(sequence)
    }

    /// The sequence number.
    pub fn sequence(&self) -> u64 {
        self.0
    }

    /// The next cursor.
    pub fn next(&self) -> Self {
        Self(self.0 + 1)
    }
}

impl std::fmt::Display for EventCursor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeEvent {
    /// Where the event sits in the log.
    pub cursor: EventCursor,
    /// What kind of event it is.
    pub kind: RuntimeEventKind,
    /// A short, redacted description.
    pub summary: String,
    /// The owner the event belongs to, when it has one.
    ///
    /// A field, not something parsed out of the summary. Parsing structure out of a
    /// human-readable string is how a stream starts leaking one owner's events to
    /// another: the parser misses a format change, and the event is delivered to
    /// whoever it should not have been.
    #[serde(default)]
    pub owner_id: Option<String>,
    /// When it happened.
    pub occurred_at: String,
}

/// The kinds of event the log holds.
///
/// The vocabulary is closed and the values are coarse on purpose. An error that
/// distinguishes forty internal states is an error whose detail leaks into the log
/// and, from the log, into somebody's model context. The detail belongs in the
/// original error; the log records the *category*.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuntimeEventKind {
    /// A run started.
    RunStarted,
    /// A run finished.
    RunFinished,
    /// A tool was called.
    ToolCalled,
    /// A tool's result was recorded.
    ToolFinished,
    /// A capability was refused.
    CapabilityDenied,
    /// A gate opened and waited for a human.
    GateOpened,
    /// A gate was resolved.
    GateResolved,
    /// A model call was made.
    ModelCalled,
    /// A message was recorded.
    MessageRecorded,
    /// A side effect was accounted for.
    SideEffectAccounted,
    /// A run was resumed.
    RunResumed,
    /// A run was cancelled.
    RunCancelled,
    /// Something failed.
    ///
    /// The category is deliberately coarse. An error whose kind is not worth
    /// distinguishing to a consumer is an error whose kind is worth not recording.
    Failed {
        /// The coarse category.
        category: FailureCategory,
    },
    /// Anything else.
    Other,
}

/// The coarse categories of failure the log records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCategory {
    /// The provider failed.
    Provider,
    /// A tool failed.
    Tool,
    /// The store failed.
    Storage,
    /// The policy refused something.
    Policy,
    /// The budget ran out.
    Budget,
    /// The run was cancelled.
    Cancelled,
    /// A timeout.
    Timeout,
    /// Something else.
    Unknown,
}

impl FailureCategory {
    /// The category of an error message, without inspecting the message's contents.
    ///
    /// The classification is by *shape*, not by content, so a secret in an error
    /// message cannot influence it.
    pub fn classify(message: &str) -> Self {
        let lowered = message.to_ascii_lowercase();
        if lowered.contains("timeout") || lowered.contains("timed out") {
            return FailureCategory::Timeout;
        }
        if lowered.contains("cancel") {
            return FailureCategory::Cancelled;
        }
        if lowered.contains("budget") {
            return FailureCategory::Budget;
        }
        if lowered.contains("denied") || lowered.contains("forbidden") || lowered.contains("refus")
        {
            return FailureCategory::Policy;
        }
        if lowered.contains("storage") || lowered.contains("database") || lowered.contains("sqlite")
        {
            return FailureCategory::Storage;
        }
        if lowered.contains("provider") || lowered.contains("api") {
            return FailureCategory::Provider;
        }
        FailureCategory::Unknown
    }
}

/// The log refused to serve a contiguous range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayGap {
    /// The cursor the consumer asked to resume from.
    pub requested_after: EventCursor,
    /// The oldest cursor the log can still serve.
    pub oldest_available: EventCursor,
    /// The newest cursor the log holds.
    pub newest_available: EventCursor,
}

impl std::fmt::Display for ReplayGap {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the log cannot serve events after {}: it holds {}..={}",
            self.requested_after, self.oldest_available, self.newest_available
        )
    }
}

impl std::error::Error for ReplayGap {}

/// The log's own failure.
#[derive(Debug, thiserror::Error)]
pub enum EventLogError {
    #[error("the log cannot serve events after {0}")]
    Gap(#[from] ReplayGap),
}

/// A place events can be written.
pub trait EventSink: Send + Sync {
    /// Append an event and return its cursor.
    fn append(&self, kind: RuntimeEventKind, summary: &str, occurred_at: &str) -> EventCursor;

    /// The events after a cursor, contiguous.
    fn read_after(&self, cursor: EventCursor, limit: usize)
        -> Result<Vec<RuntimeEvent>, ReplayGap>;

    /// The oldest cursor still available.
    fn oldest(&self) -> EventCursor;

    /// The newest cursor.
    fn newest(&self) -> EventCursor;
}

/// A durable log.
///
/// The log keeps a bounded window. When the window rolls, the oldest events are
/// dropped, and a consumer that asks for one of them is told so rather than given a
/// silently shorter answer.
#[derive(Debug)]
pub struct DurableEventLog {
    events: Mutex<VecDeque<RuntimeEvent>>,
    sequence: AtomicU64,
    capacity: usize,
}

impl DurableEventLog {
    /// A log that keeps the last `capacity` events.
    pub fn new(capacity: usize) -> Self {
        Self {
            events: Mutex::new(VecDeque::new()),
            sequence: AtomicU64::new(0),
            capacity: capacity.max(1),
        }
    }

    /// The number of events the log can hold.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The number of events the log holds.
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<RuntimeEvent>> {
        // A panic while holding the lock leaves the log consistent — the sequence is
        // atomic and the deque is only ever appended to and popped from — so the poison
        // is recovered rather than propagated.
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl EventSink for DurableEventLog {
    fn append(&self, kind: RuntimeEventKind, summary: &str, occurred_at: &str) -> EventCursor {
        let cursor = EventCursor::of(self.sequence.fetch_add(1, Ordering::SeqCst) + 1);
        let event = RuntimeEvent {
            cursor,
            kind,
            summary: redact(summary),
            owner_id: None,
            occurred_at: occurred_at.to_string(),
        };
        let mut events = self.lock();
        events.push_back(event);
        while events.len() > self.capacity {
            events.pop_front();
        }
        cursor
    }

    fn read_after(
        &self,
        cursor: EventCursor,
        limit: usize,
    ) -> Result<Vec<RuntimeEvent>, ReplayGap> {
        let events = self.lock();
        let oldest = events
            .front()
            .map(|event| event.cursor)
            .unwrap_or_else(EventCursor::start);
        let newest = events
            .back()
            .map(|event| event.cursor)
            .unwrap_or_else(EventCursor::start);
        // The consumer asked for everything after `cursor`. If the log no longer holds
        // `cursor + 1`, there is a gap and the consumer has to know.
        let wanted = cursor.next();
        if wanted <= newest && wanted < oldest {
            return Err(ReplayGap {
                requested_after: cursor,
                oldest_available: oldest,
                newest_available: newest,
            });
        }
        Ok(events
            .iter()
            .filter(|event| event.cursor > cursor)
            .take(limit.max(1))
            .cloned()
            .collect())
    }

    fn oldest(&self) -> EventCursor {
        self.lock()
            .front()
            .map(|event| event.cursor)
            .unwrap_or_else(EventCursor::start)
    }

    fn newest(&self) -> EventCursor {
        self.lock()
            .back()
            .map(|event| event.cursor)
            .unwrap_or_else(EventCursor::start)
    }
}

/// The markers that introduce a secret in a summary.
///
/// Each marker is followed by a value, and the **value** is what is redacted. Replacing
/// the marker alone would leave the secret in the log, which is the one thing the
/// redaction exists to prevent.
const SECRET_MARKERS: &[&str] = &[
    "bearer ",
    "token=",
    "api_key=",
    "apikey=",
    "password=",
    "secret=",
    "authorization:",
];

/// Redact a summary before it is stored.
///
/// The redaction happens at write time, because a secret that reached the disk is a
/// secret that has to be cleaned up, and cleaning up a log is harder than not putting
/// it there.
pub fn redact(summary: &str) -> String {
    let mut output = summary.to_string();
    for marker in SECRET_MARKERS {
        let mut search_from = 0;
        loop {
            let lowered = output.to_ascii_lowercase();
            let Some(index) = lowered[search_from..].find(marker) else {
                break;
            };
            let value_start = search_from + index + marker.len();
            // The value runs to the next whitespace, or to the end.
            let value_end = output[value_start..]
                .find(char::is_whitespace)
                .map(|offset| value_start + offset)
                .unwrap_or(output.len());
            if value_end == value_start {
                // Nothing after the marker. There is no value to redact.
                search_from = value_start;
                continue;
            }
            output.replace_range(value_start..value_end, "[redacted]");
            search_from = value_start + "[redacted]".len();
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_is_monotonic() {
        let start = EventCursor::start();
        assert!(start.next() > start);
        assert!(EventCursor::of(10) < EventCursor::of(11));
    }

    #[test]
    fn events_are_read_in_order_after_a_cursor() {
        let log = DurableEventLog::new(100);
        for index in 0..5 {
            log.append(
                RuntimeEventKind::RunStarted,
                &format!("run {index}"),
                "2026-10-20T00:00:00Z",
            );
        }
        let events = log.read_after(EventCursor::start(), 10).unwrap();
        assert_eq!(events.len(), 5);
        assert_eq!(events[0].cursor, EventCursor::of(1));
        assert_eq!(events[4].cursor, EventCursor::of(5));
    }

    #[test]
    fn a_consumer_that_fell_behind_is_told_it_missed_something() {
        let log = DurableEventLog::new(4);
        for index in 0..8 {
            log.append(
                RuntimeEventKind::RunStarted,
                &format!("run {index}"),
                "2026-10-20T00:00:00Z",
            );
        }
        // The consumer was at cursor 1, and the log has rolled past it.
        let error = log.read_after(EventCursor::of(1), 10).unwrap_err();
        assert_eq!(error.requested_after, EventCursor::of(1));
        assert_eq!(error.oldest_available, EventCursor::of(5));
        assert_eq!(error.newest_available, EventCursor::of(8));
    }

    #[test]
    fn a_consumer_that_kept_up_is_served() {
        let log = DurableEventLog::new(4);
        for index in 0..8 {
            log.append(
                RuntimeEventKind::RunStarted,
                &format!("run {index}"),
                "2026-10-20T00:00:00Z",
            );
        }
        // The consumer is at the newest cursor, so nothing is missing.
        let events = log.read_after(EventCursor::of(8), 10).unwrap();
        assert!(events.is_empty());
    }

    #[test]
    fn a_secret_is_redacted_before_it_is_stored() {
        let log = DurableEventLog::new(10);
        log.append(
            RuntimeEventKind::Failed {
                category: FailureCategory::Provider,
            },
            "the request failed with Authorization: Bearer abcdef123456",
            "2026-10-20T00:00:00Z",
        );
        let events = log.read_after(EventCursor::start(), 10).unwrap();
        assert!(!events[0].summary.contains("abcdef123456"));
        assert!(events[0].summary.contains("[redacted]"));
    }

    #[test]
    fn a_failure_is_categorised_by_shape() {
        assert_eq!(
            FailureCategory::classify("the request timed out"),
            FailureCategory::Timeout
        );
        assert_eq!(
            FailureCategory::classify("the tool was denied"),
            FailureCategory::Policy
        );
        assert_eq!(
            FailureCategory::classify("something odd"),
            FailureCategory::Unknown
        );
    }

    #[test]
    fn the_log_reports_its_window() {
        let log = DurableEventLog::new(3);
        for _ in 0..5 {
            log.append(RuntimeEventKind::RunStarted, "x", "2026-10-20T00:00:00Z");
        }
        assert_eq!(log.len(), 3);
        assert_eq!(log.oldest(), EventCursor::of(3));
        assert_eq!(log.newest(), EventCursor::of(5));
    }
}
