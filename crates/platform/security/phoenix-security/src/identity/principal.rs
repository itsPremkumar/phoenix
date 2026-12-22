use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::identity::permission::Role;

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

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                let stripped = value
                    .strip_prefix(concat!($prefix, "_"))
                    .unwrap_or(value);
                Uuid::parse_str(stripped)
                    .map(Self)
                    .map_err(|_| IdParseError {
                        kind: $kind,
                        value: value.to_string(),
                    })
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
    UserId,
    "usr",
    "user"
);
id_type!(
    SessionId,
    "ses",
    "session"
);
id_type!(
    TokenId,
    "pat",
    "token"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalKind {
    Session,
    PersonalAccessToken,
    Service,
    Anonymous,
}

impl PrincipalKind {
    #[must_use]
    pub fn is_human(self) -> bool {
        matches!(
            self,
            PrincipalKind::Session | PrincipalKind::PersonalAccessToken
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    pub id: UserId,
    pub kind: PrincipalKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub roles: BTreeSet<Role>,
    #[serde(default)]
    pub scopes: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_id: Option<TokenId>,
}

impl Principal {
    #[must_use]
    pub fn anonymous() -> Self {
        Self {
            id: UserId::from_uuid(Uuid::nil()),
            kind: PrincipalKind::Anonymous,
            email: None,
            display_name: None,
            roles: BTreeSet::new(),
            scopes: BTreeSet::new(),
            token_id: None,
        }
    }

    #[must_use]
    pub fn service() -> Self {
        let mut roles = BTreeSet::new();
        roles.insert(Role::Owner);
        Self {
            id: UserId::from_uuid(Uuid::nil()),
            kind: PrincipalKind::Service,
            email: None,
            display_name: Some("service".into()),
            roles,
            scopes: BTreeSet::new(),
            token_id: None,
        }
    }

    #[must_use]
    pub fn local_operator() -> Self {
        let mut roles = BTreeSet::new();
        roles.insert(Role::Owner);
        Self {
            id: UserId::from_uuid(Uuid::nil()),
            kind: PrincipalKind::Service,
            email: None,
            display_name: Some("local operator".into()),
            roles,
            scopes: BTreeSet::new(),
            token_id: None,
        }
    }

    pub fn user(id: UserId, email: impl Into<String>, roles: BTreeSet<Role>) -> Self {
        Self {
            id,
            kind: PrincipalKind::Session,
            email: Some(email.into()),
            display_name: None,
            roles,
            scopes: BTreeSet::new(),
            token_id: None,
        }
    }

    #[must_use]
    pub fn is_authenticated(&self) -> bool {
        self.kind != PrincipalKind::Anonymous
    }

    #[must_use]
    pub fn can_own_resources(&self) -> bool {
        matches!(
            self.kind,
            PrincipalKind::Session | PrincipalKind::PersonalAccessToken
        )
    }

    #[must_use]
    pub fn has_role(&self, role: Role) -> bool {
        self.roles.contains(&role)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip_through_strings() {
        let id = UserId::new();
        let text = id.to_string();
        assert!(text.starts_with("usr_"));
        assert_eq!(text.parse::<UserId>().unwrap(), id);
    }

    #[test]
    fn ids_reject_garbage() {
        assert!("not-a-uuid".parse::<UserId>().is_err());
    }

    #[test]
    fn anonymous_principal_has_no_roles() {
        let principal = Principal::anonymous();
        assert!(!principal.is_authenticated());
        assert!(!principal.can_own_resources());
        assert!(principal.roles.is_empty());
    }

    #[test]
    fn service_principal_cannot_own_user_data() {
        let principal = Principal::service();
        assert!(principal.is_authenticated());
        assert!(!principal.can_own_resources());
        assert!(principal.has_role(Role::Owner));
    }
}
