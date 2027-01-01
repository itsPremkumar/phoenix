use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid {kind} identifier: {value}")]
pub struct IdParseError {
    pub kind: &'static str,
    pub value: String,
}

/// Define a UUID identifier with a readable prefix and an explicit parse-error type.
///
/// Invoke this macro as `id_type!(Name, "prefix", "kind", ErrorType)`. The final
/// argument must be a type identifier with public `kind: &'static str` and
/// `value: String` fields that implements `Display`. The generated identifier
/// uses that type as its `FromStr` error and for serde parse errors.
///
/// The invoking crate must provide `serde` and `uuid` dependencies.
#[macro_export]
macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident, $prefix:literal, $kind:literal, $error_type:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(::uuid::Uuid);

        impl $name {
            #[doc = concat!("Create a new time-ordered `", stringify!($name), "`.")]
            pub fn new() -> Self {
                Self(::uuid::Uuid::now_v7())
            }

            pub fn from_uuid(uuid: ::uuid::Uuid) -> Self {
                Self(uuid)
            }

            pub fn as_uuid(&self) -> ::uuid::Uuid {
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

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{}_{}", $prefix, self.0)
            }
        }

        impl ::std::fmt::Debug for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                write!(f, "{}_{}", $prefix, self.0)
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = $error_type;

            fn from_str(input: &str) -> ::std::result::Result<Self, Self::Err> {
                let stripped = input
                    .strip_prefix(concat!($prefix, "_"))
                    .unwrap_or(input);
                ::uuid::Uuid::parse_str(stripped)
                    .map(Self)
                    .map_err(|_| $error_type {
                        kind: $kind,
                        value: input.to_string(),
                    })
            }
        }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::std::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.to_string())
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::std::result::Result<Self, D::Error> {
                let raw = <String as ::serde::Deserialize<'de>>::deserialize(deserializer)?;
                raw.parse().map_err(::serde::de::Error::custom)
            }
        }
    };
}

crate::id_type!(ThreadId, "thr", "thread", IdParseError);
crate::id_type!(RunId, "run", "run", IdParseError);
crate::id_type!(GoalId, "goal", "goal", IdParseError);
crate::id_type!(TaskId, "task", "task", IdParseError);
crate::id_type!(MessageId, "msg", "message", IdParseError);
crate::id_type!(MemoryId, "mem", "memory", IdParseError);
crate::id_type!(AgentId, "agt", "agent", IdParseError);
crate::id_type!(SwarmId, "swm", "swarm", IdParseError);
crate::id_type!(AgentMessageId, "amsg", "agent message", IdParseError);
crate::id_type!(EventId, "evt", "event", IdParseError);
crate::id_type!(ApprovalId, "apr", "approval", IdParseError);
crate::id_type!(ArtifactId, "art", "artifact", IdParseError);
crate::id_type!(AutomationId, "auto", "automation", IdParseError);

/// Mint a short, prefixed identifier: `{prefix}-{first `len` hex chars of a UUID v4}`.
///
/// The canonical helper for the many record types whose IDs need a readable
/// prefix and a short random suffix (jobs, lanes, subagents, company objects).
/// The `len` characters are taken from `Uuid::simple()` (32 lowercase hex chars).
#[must_use]
pub fn short_id(prefix: &str, len: usize) -> String {
    let hex: String = Uuid::new_v4()
        .simple()
        .to_string()
        .chars()
        .take(len)
        .collect();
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
        assert_eq!(err.value, "not-a-uuid");
    }

    #[test]
    fn serializes_as_prefixed_string() {
        let id = ThreadId::new();
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{id}\""));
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
