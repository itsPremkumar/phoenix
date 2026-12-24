use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EventCursor(u64);

impl EventCursor {
    #[must_use]
    pub fn start() -> Self {
        Self(0)
    }

    #[must_use]
    pub fn of(sequence: u64) -> Self {
        Self(sequence)
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.0
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn next(&self) -> Self {
        Self(self.0 + 1)
    }
}

impl std::fmt::Display for EventCursor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeEvent {
    pub cursor: EventCursor,
    pub kind: RuntimeEventKind,
    pub summary: String,
    #[serde(default)]
    pub owner_id: Option<String>,
    pub occurred_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuntimeEventKind {
    RunStarted,
    RunFinished,
    ToolCalled,
    ToolFinished,
    CapabilityDenied,
    GateOpened,
    GateResolved,
    ModelCalled,
    MessageRecorded,
    SideEffectAccounted,
    RunResumed,
    RunCancelled,
    Failed { category: FailureCategory },
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCategory {
    Provider,
    Tool,
    Storage,
    Policy,
    Budget,
    Cancelled,
    Timeout,
    Unknown,
}

impl FailureCategory {
    #[must_use]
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayGap {
    pub requested_after: EventCursor,
    pub oldest_available: EventCursor,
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

#[derive(Debug, thiserror::Error)]
pub enum EventLogError {
    #[error("the log cannot serve events after {0}")]
    Gap(#[from] ReplayGap),
}

pub trait EventSink: Send + Sync {
    fn append(&self, kind: RuntimeEventKind, summary: &str, occurred_at: &str) -> EventCursor;

    /// Replays the events recorded after `cursor`.
    ///
    /// # Errors
    ///
    /// Returns a [`ReplayGap`] when the requested events were already evicted
    /// from the retained window.
    fn read_after(&self, cursor: EventCursor, limit: usize)
        -> Result<Vec<RuntimeEvent>, ReplayGap>;

    fn oldest(&self) -> EventCursor;

    fn newest(&self) -> EventCursor;
}

#[derive(Debug)]
pub struct DurableEventLog {
    events: Mutex<VecDeque<RuntimeEvent>>,
    sequence: AtomicU64,
    capacity: usize,
}

impl DurableEventLog {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            events: Mutex::new(VecDeque::new()),
            sequence: AtomicU64::new(0),
            capacity: capacity.max(1),
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<RuntimeEvent>> {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
            .map_or_else(EventCursor::start, |event| event.cursor);
        let newest = events
            .back()
            .map_or_else(EventCursor::start, |event| event.cursor);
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
            .map_or_else(EventCursor::start, |event| event.cursor)
    }

    fn newest(&self) -> EventCursor {
        self.lock()
            .back()
            .map_or_else(EventCursor::start, |event| event.cursor)
    }
}

const SECRET_MARKERS: &[&str] = &[
    "bearer ",
    "token=",
    "api_key=",
    "apikey=",
    "password=",
    "secret=",
    "authorization:",
];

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
            let value_end = output[value_start..]
                .find(char::is_whitespace)
                .map_or(output.len(), |offset| value_start + offset);
            if value_end == value_start {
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
        let events = log.read_after(EventCursor::of(8), 10).unwrap();
        assert_eq!(events.len(), 0);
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
