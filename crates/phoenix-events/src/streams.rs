//! The event stream contract.
//!
//! A consumer that follows a live stream needs to know four things that a plain
//! cursor does not tell it:
//!
//! * **Access.** May this consumer see this event at all? Some events carry the
//!   operator's own content, and a stream that exposes them to another tenant is a
//!   leak.
//! * **Admission.** May this consumer *receive* this event? Access says the event
//!   exists for them; admission says the stream may carry it to them right now. A
//!   consumer that is behind, or that has lost its place, is not admitted.
//! * **Lag.** How far behind is the consumer? A consumer that is a thousand events
//!   behind needs to know, because the answer is "rebase", not "keep reading".
//! * **Redaction.** What may the event look like on the way out? A stream carries
//!   events to places the log does not, and the redaction may be stricter.
//!
//! The rebase case is the one that matters. When a consumer falls out of the window,
//! the stream does not skip ahead silently. It tells the consumer to rebase, and the
//! consumer re-reads from a snapshot.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::log::{EventCursor, RuntimeEvent, RuntimeEventKind};

/// Who is consuming the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamConsumer {
    /// The consumer's identifier.
    pub id: String,
    /// The owner whose events the consumer may see. `None` means the consumer may see
    /// events with no owner.
    pub owner_id: Option<String>,
}

/// Whether a consumer may see an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessDecision {
    /// The consumer may see it.
    Allow,
    /// The consumer may not see it.
    Deny { reason: String },
}

/// Whether a consumer may receive it right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionDecision {
    /// The event is admitted.
    Admit,
    /// The consumer has to rebase before it may receive anything more.
    Rebase {
        /// The cursor the consumer must re-read from.
        from: EventCursor,
        /// Why.
        reason: String,
    },
}

/// The live stream.
#[derive(Debug)]
pub struct EventStream {
    events: Mutex<VecDeque<RuntimeEvent>>,
    capacity: usize,
}

impl EventStream {
    /// A stream that keeps the last `capacity` events.
    pub fn new(capacity: usize) -> Self {
        Self {
            events: Mutex::new(VecDeque::new()),
            capacity: capacity.max(1),
        }
    }

    /// Publish an event.
    pub fn publish(&self, event: RuntimeEvent) {
        let mut events = self.lock();
        events.push_back(event);
        while events.len() > self.capacity {
            events.pop_front();
        }
    }

    /// The events a consumer may receive after its cursor.
    ///
    /// The three decisions are applied in order, and the order is the point: access
    /// first, because a consumer that may not see an event is never told about it;
    /// admission second, because a consumer that has lost its place has to rebase
    /// before it reads anything more; redaction last, because the shape of the stream
    /// is fixed by the time the content is chosen.
    pub fn receive(
        &self,
        consumer: &StreamConsumer,
        after: EventCursor,
        limit: usize,
    ) -> EventOutcome {
        let events = self.lock();
        let oldest = events
            .front()
            .map(|event| event.cursor)
            .unwrap_or_else(EventCursor::start);
        let newest = events
            .back()
            .map(|event| event.cursor)
            .unwrap_or_else(EventCursor::start);

        // Admission: a consumer that has fallen out of the window must rebase.
        let wanted = after.next();
        if wanted <= newest && wanted < oldest {
            return EventOutcome::Rebase {
                from: oldest,
                reason: format!(
                    "the consumer is at {after} and the stream holds {oldest}..={newest}"
                ),
            };
        }

        let mut delivered = Vec::new();
        let mut cursor = after;
        for event in events.iter().filter(|event| event.cursor > after) {
            match access(consumer, event) {
                AccessDecision::Deny { .. } => {
                    // A denied event is skipped silently. Its *existence* is not
                    // disclosed, because disclosing that an event exists is itself a
                    // disclosure.
                    cursor = event.cursor;
                    continue;
                }
                AccessDecision::Allow => {}
            }
            delivered.push(redact_for_stream(event));
            cursor = event.cursor;
            if delivered.len() >= limit.max(1) {
                break;
            }
        }
        EventOutcome::Events {
            events: delivered,
            cursor,
            lag: newest.sequence().saturating_sub(cursor.sequence()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<RuntimeEvent>> {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// What the stream gave a consumer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventOutcome {
    /// The events, and the cursor to resume from.
    Events {
        events: Vec<RuntimeEvent>,
        cursor: EventCursor,
        /// How many events the consumer is behind the newest.
        lag: u64,
    },
    /// The consumer has to rebase.
    Rebase {
        from: EventCursor,
        reason: String,
    },
}

/// Whether a consumer may see an event.
///
/// An event with no owner is visible to every consumer. An event with an owner is
/// visible only to that owner, and to a consumer with no owner scope at all — which
/// is an operator, not a tenant.
pub fn access(consumer: &StreamConsumer, event: &RuntimeEvent) -> AccessDecision {
    let owner = event_owner(event);
    match (owner, consumer.owner_id.as_deref()) {
        (None, _) => AccessDecision::Allow,
        (Some(_), None) => AccessDecision::Allow,
        (Some(event_owner), Some(consumer_owner)) => {
            if event_owner == consumer_owner {
                AccessDecision::Allow
            } else {
                AccessDecision::Deny {
                    reason: "the event belongs to another owner".to_string(),
                }
            }
        }
    }
}

/// The owner of an event, if it has one.
///
/// The owner is a field on the event. It is not derived from the event's kind, because
/// a kind is a category and a category does not say whose content it is: a message
/// recorded by an operator is theirs, and a run started on their behalf is theirs too.
fn event_owner(event: &RuntimeEvent) -> Option<&str> {
    event.owner_id.as_deref()
}

/// Redact an event for the stream.
///
/// The stream redaction is stricter than the log redaction, because a stream carries
/// events to places the log does not: a browser, another tenant, a webhook. An event
/// summary longer than the limit is truncated rather than sent whole.
pub fn redact_for_stream(event: &RuntimeEvent) -> RuntimeEvent {
    const MAX_STREAM_SUMMARY: usize = 512;
    let mut redacted = event.clone();
    if redacted.summary.len() > MAX_STREAM_SUMMARY {
        let mut end = MAX_STREAM_SUMMARY;
        while end > 0 && !redacted.summary.is_char_boundary(end) {
            end -= 1;
        }
        redacted.summary = format!(
            "{}\n[truncated: {} bytes omitted]",
            &redacted.summary[..end],
            redacted.summary.len() - end
        );
    }
    redacted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(cursor: u64, summary: &str) -> RuntimeEvent {
        RuntimeEvent {
            cursor: EventCursor::of(cursor),
            kind: RuntimeEventKind::RunStarted,
            summary: summary.to_string(),
            owner_id: None,
            occurred_at: "2026-10-20T00:00:00Z".to_string(),
        }
    }

    /// An event that belongs to an owner.
    fn owned_event(cursor: u64, owner: &str, summary: &str) -> RuntimeEvent {
        RuntimeEvent {
            owner_id: Some(owner.to_string()),
            ..event(cursor, summary)
        }
    }

    #[test]
    fn a_consumer_receives_the_events_after_its_cursor() {
        let stream = EventStream::new(100);
        stream.publish(event(1, "one"));
        stream.publish(event(2, "two"));
        let consumer = StreamConsumer {
            id: "c1".to_string(),
            owner_id: None,
        };
        let outcome = stream.receive(&consumer, EventCursor::start(), 10);
        match outcome {
            EventOutcome::Events { events, cursor, .. } => {
                assert_eq!(events.len(), 2);
                assert_eq!(cursor, EventCursor::of(2));
            }
            other => panic!("expected events, got {other:?}"),
        }
    }

    #[test]
    fn a_consumer_that_fell_behind_is_told_to_rebase() {
        let stream = EventStream::new(2);
        stream.publish(event(1, "one"));
        stream.publish(event(2, "two"));
        stream.publish(event(3, "three"));
        stream.publish(event(4, "four"));
        let consumer = StreamConsumer {
            id: "c1".to_string(),
            owner_id: None,
        };
        let outcome = stream.receive(&consumer, EventCursor::of(1), 10);
        assert!(matches!(outcome, EventOutcome::Rebase { .. }));
    }

    #[test]
    fn an_event_belonging_to_another_owner_is_not_delivered() {
        let stream = EventStream::new(100);
        stream.publish(owned_event(1, "user-2", "something the operator said"));
        let consumer = StreamConsumer {
            id: "c1".to_string(),
            owner_id: Some("user-1".to_string()),
        };
        let outcome = stream.receive(&consumer, EventCursor::start(), 10);
        match outcome {
            EventOutcome::Events { events, .. } => assert!(events.is_empty()),
            other => panic!("expected events, got {other:?}"),
        }
    }

    #[test]
    fn a_consumer_that_may_not_see_an_event_is_not_told_the_event_exists() {
        let stream = EventStream::new(100);
        stream.publish(owned_event(1, "user-2", "a private note"));
        let consumer = StreamConsumer {
            id: "c1".to_string(),
            owner_id: Some("user-1".to_string()),
        };
        let outcome = stream.receive(&consumer, EventCursor::start(), 10);
        match outcome {
            EventOutcome::Events { events, cursor, .. } => {
                assert!(events.is_empty());
                // The cursor still advances, so the consumer does not keep asking for an
                // event it may never see.
                assert_eq!(cursor, EventCursor::of(1));
            }
            other => panic!("expected events, got {other:?}"),
        }
    }

    #[test]
    fn a_long_summary_is_truncated_on_the_stream() {
        let stream = EventStream::new(100);
        stream.publish(event(1, &"x".repeat(2_000)));
        let consumer = StreamConsumer {
            id: "c1".to_string(),
            owner_id: None,
        };
        let outcome = stream.receive(&consumer, EventCursor::start(), 10);
        match outcome {
            EventOutcome::Events { events, .. } => {
                assert!(events[0].summary.len() < 2_000);
                assert!(events[0].summary.contains("truncated"));
            }
            other => panic!("expected events, got {other:?}"),
        }
    }

    #[test]
    fn the_lag_is_reported() {
        let stream = EventStream::new(100);
        for index in 1..=5 {
            stream.publish(event(index, "x"));
        }
        let consumer = StreamConsumer {
            id: "c1".to_string(),
            owner_id: None,
        };
        let outcome = stream.receive(&consumer, EventCursor::of(3), 1);
        match outcome {
            EventOutcome::Events { lag, .. } => assert_eq!(lag, 1),
            other => panic!("expected events, got {other:?}"),
        }
    }
}
