//! Stable, prefixed identifiers for every durable Phoenix entity.
//!
//! Identifiers are UUIDv7 (time ordered) rendered as `prefix_uuid`. Prefixes make logs and
//! database rows self-describing without a join, and UUIDv7 keeps index locality reasonable
//! for append-only tables such as `run_events`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Error returned when an identifier string cannot be parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid {kind} identifier: {value}")]
pub struct IdParseError {
    pub kind: &'static str,
    pub value: String,
}

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident, $prefix:literal, $kind:literal) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Uuid);

        impl $name {
            #[doc = concat!("Create a new time-ordered `", stringify!($name), "`.")]
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            /// Wrap an existing UUID.
            pub fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            /// Access the underlying UUID.
            pub fn as_uuid(&self) -> Uuid {
                self.0
            }

            /// Stable string prefix for this identifier family.
            pub const PREFIX: &'static str = $prefix;

            /// Render without the prefix (used for external ids such as OpenAI-style ids).
            pub fn simple(&self) -> String {
                self.0.to_string()
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}_{}", $prefix, self.0)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}_{}", $prefix, self.0)
            }
        }

        impl FromStr for $name {
            type Err = IdParseError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                let stripped = s
                    .strip_prefix(concat!($prefix, "_"))
                    .unwrap_or(s);
                Uuid::parse_str(stripped)
                    .map(Self)
                    .map_err(|_| IdParseError { kind: $kind, value: s.to_string() })
            }
        }

        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.to_string())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = String::deserialize(deserializer)?;
                raw.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}

id_type!(
    /// A conversation thread.
    ThreadId, "thr", "thread"
);
id_type!(
    /// A single agent execution.
    RunId, "run", "run"
);
id_type!(
    /// A durable goal owned by the orchestrator.
    GoalId, "goal", "goal"
);
id_type!(
    /// A unit of work inside a goal.
    TaskId, "task", "task"
);
id_type!(
    /// A single message in a thread.
    MessageId, "msg", "message"
);
id_type!(
    /// A memory record.
    MemoryId, "mem", "memory"
);
id_type!(
    /// A specialist agent definition or instance.
    AgentId, "agt", "agent"
);
id_type!(
    /// A bounded workforce bound to one goal's task graph.
    SwarmId, "swm", "swarm"
);
id_type!(
    /// A message exchanged between bots (distinct from thread messages).
    AgentMessageId, "amsg", "agent message"
);
id_type!(
    /// A persisted event in the execution log.
    EventId, "evt", "event"
);
id_type!(
    /// A human-in-the-loop approval request.
    ApprovalId, "apr", "approval"
);
id_type!(
    /// A registered artifact produced by a run.
    ArtifactId, "art", "artifact"
);
id_type!(
    /// A scheduled automation job.
    AutomationId, "auto", "automation"
);

impl ThreadId {
    /// Deterministic nil identifier, useful in tests and for "no thread" cases.
    pub fn nil() -> Self {
        Self(Uuid::nil())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_with_prefix() {
        let id = RunId::new();
        let rendered = id.to_string();
        assert!(rendered.starts_with("run_"));
        let parsed: RunId = rendered.parse().unwrap();
        assert_eq!(id, parsed);
    }

    #[test]
    fn accepts_bare_uuid() {
        let uuid = Uuid::now_v7();
        let parsed: TaskId = uuid.to_string().parse().unwrap();
        assert_eq!(parsed.as_uuid(), uuid);
    }

    #[test]
    fn rejects_garbage() {
        let err = "not-a-uuid".parse::<GoalId>().unwrap_err();
        assert_eq!(err.kind, "goal");
    }

    #[test]
    fn serializes_as_prefixed_string() {
        let id = ThreadId::new();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{}\"", id));
        let back: ThreadId = serde_json::from_str(&json).unwrap();
        assert_eq!(id, back);
    }

    #[test]
    fn ids_are_time_ordered() {
        let a = MessageId::new();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = MessageId::new();
        assert!(a < b, "uuid v7 identifiers must sort by creation time");
    }
}
