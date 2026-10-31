use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;

/// Lifecycle status attached to a directional thread-spawn edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadSpawnEdgeStatus {
    /// The child thread is still live or resumable as an open spawned agent.
    Open,
    /// The child thread has been closed from the parent/child graph's perspective.
    Closed,
}

impl ThreadSpawnEdgeStatus {
    /// The string the persisted edge carries for this status.
    ///
    /// This matches the serde representation, so the stored column and the
    /// serialized value agree by construction.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

/// A thread identifier.
///
/// Minimal local replacement for `codex_protocol::ThreadId`, which is not being
/// ported. It wraps a UUID — the identifier format both the original crate and
/// Phoenix use — and provides exactly the surface the store trait needs:
/// parsing, generation, ordering and serde transparency.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ThreadId(Uuid);

impl ThreadId {
    /// Parses the canonical hyphenated UUID form of a thread id.
    pub fn from_string(value: &str) -> Result<Self, uuid::Error> {
        Ok(Self(Uuid::parse_str(value)?))
    }

    /// Generates a fresh random thread id.
    pub fn generate() -> Self {
        Self(Uuid::new_v4())
    }

    /// The underlying UUID.
    #[must_use]
    pub const fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl fmt::Display for ThreadId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl fmt::Debug for ThreadId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ThreadId({})", self.0)
    }
}

impl FromStr for ThreadId {
    type Err = uuid::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::from_string(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::from_str;
    use serde_json::to_string;

    #[test]
    fn thread_spawn_edge_status_serializes_as_snake_case() {
        assert_eq!(
            to_string(&ThreadSpawnEdgeStatus::Open).expect("open status should serialize"),
            "\"open\""
        );
        assert_eq!(
            to_string(&ThreadSpawnEdgeStatus::Closed).expect("closed status should serialize"),
            "\"closed\""
        );
        assert_eq!(
            from_str::<ThreadSpawnEdgeStatus>("\"open\"").expect("open status should deserialize"),
            ThreadSpawnEdgeStatus::Open
        );
        assert_eq!(
            from_str::<ThreadSpawnEdgeStatus>("\"closed\"")
                .expect("closed status should deserialize"),
            ThreadSpawnEdgeStatus::Closed
        );
    }

    #[test]
    fn thread_id_round_trips_through_its_string_form() {
        let thread_id = ThreadId::generate();
        let parsed = ThreadId::from_string(&thread_id.to_string()).expect("valid thread id");
        assert_eq!(parsed, thread_id);
        assert_eq!(parsed.as_uuid(), thread_id.as_uuid());
    }

    #[test]
    fn thread_id_is_transparent_over_serde() {
        let value = "\"00000000-0000-0000-0000-000000000001\"";
        let parsed: ThreadId = from_str_thread(value);
        assert_eq!(
            serde_json::to_string(&parsed).expect("thread id serializes"),
            value
        );
    }

    fn from_str_thread(value: &str) -> ThreadId {
        serde_json::from_str(value).expect("thread id deserializes")
    }
}
