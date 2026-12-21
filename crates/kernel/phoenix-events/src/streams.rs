use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::log::{EventCursor, RuntimeEvent};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamConsumer {
    pub id: String,
    pub owner_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccessDecision {
    Allow,
    Deny { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionDecision {
    Admit,
    Rebase {
        from: EventCursor,
        reason: String,
    },
}

#[derive(Debug)]
pub struct EventStream {
    events: Mutex<VecDeque<RuntimeEvent>>,
    capacity: usize,
}

impl EventStream {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            events: Mutex::new(VecDeque::new()),
            capacity: capacity.max(1),
        }
    }

    pub fn publish(&self, event: RuntimeEvent) {
        let mut events = self.lock();
        events.push_back(event);
        while events.len() > self.capacity {
            events.pop_front();
        }
    }

    pub fn receive(
        &self,
        consumer: &StreamConsumer,
        after: EventCursor,
        limit: usize,
    ) -> EventOutcome {
        let events = self.lock();
        let oldest = events
            .front()
            .map_or_else(EventCursor::start, |event| event.cursor);
        let newest = events
            .back()
            .map_or_else(EventCursor::start, |event| event.cursor);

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
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventOutcome {
    Events {
        events: Vec<RuntimeEvent>,
        cursor: EventCursor,
        lag: u64,
    },
    Rebase { from: EventCursor, reason: String },
}

#[must_use]
pub fn access(consumer: &StreamConsumer, event: &RuntimeEvent) -> AccessDecision {
    let owner = event_owner(event);
    match (owner, consumer.owner_id.as_deref()) {
        (None, _) | (Some(_), None) => AccessDecision::Allow,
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

fn event_owner(event: &RuntimeEvent) -> Option<&str> {
    event.owner_id.as_deref()
}

#[must_use]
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
    use crate::log::RuntimeEventKind;

    fn event(cursor: u64, summary: &str) -> RuntimeEvent {
        RuntimeEvent {
            cursor: EventCursor::of(cursor),
            kind: RuntimeEventKind::RunStarted,
            summary: summary.to_string(),
            owner_id: None,
            occurred_at: "2026-10-20T00:00:00Z".to_string(),
        }
    }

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
            EventOutcome::Rebase { .. } => panic!("expected events, got a rebase"),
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
            EventOutcome::Events { events, .. } => assert_eq!(events.len(), 0),
            EventOutcome::Rebase { .. } => panic!("expected events, got a rebase"),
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
                assert_eq!(events.len(), 0);
                assert_eq!(cursor, EventCursor::of(1));
            }
            EventOutcome::Rebase { .. } => panic!("expected events, got a rebase"),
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
            EventOutcome::Rebase { .. } => panic!("expected events, got a rebase"),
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
            EventOutcome::Rebase { .. } => panic!("expected events, got a rebase"),
        }
    }
}
