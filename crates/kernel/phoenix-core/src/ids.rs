use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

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

            pub fn from_uuid(uuid: Uuid) -> Self {
                Self(uuid)
            }

            pub fn as_uuid(&self) -> Uuid {
                self.0
            }

            pub const PREFIX: &'static str = $prefix;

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
    ThreadId, "thr", "thread"
);
id_type!(
    RunId, "run", "run"
);
id_type!(
    GoalId, "goal", "goal"
);
id_type!(
    TaskId, "task", "task"
);
id_type!(
    MessageId, "msg", "message"
);
id_type!(
    MemoryId, "mem", "memory"
);
id_type!(
    AgentId, "agt", "agent"
);
id_type!(
    SwarmId, "swm", "swarm"
);
id_type!(
    AgentMessageId, "amsg", "agent message"
);
id_type!(
    EventId, "evt", "event"
);
id_type!(
    ApprovalId, "apr", "approval"
);
id_type!(
    ArtifactId, "art", "artifact"
);
id_type!(
    AutomationId, "auto", "automation"
);

/// Mint a short, prefixed identifier: `{prefix}-{first `len` hex chars of a UUID v4}`.
///
/// The canonical helper for the many record types whose IDs need a readable
/// prefix and a short random suffix (jobs, lanes, subagents, company objects).
/// The `len` characters are taken from `Uuid::simple()` (32 lowercase hex chars).
#[must_use]
pub fn short_id(prefix: &str, len: usize) -> String {
    let hex: String = Uuid::new_v4().simple().to_string().chars().take(len).collect();
    format!("{prefix}-{hex}")
}

impl ThreadId {
    #[must_use]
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
