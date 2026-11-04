//! Principals: the resolved identity behind every authenticated request.
//!
//! A principal is *derived*, never trusted from the request body. The HTTP layer resolves a
//! principal from a session cookie, a personal access token, or the configured static service
//! token, and hands it to the rest of the runtime. Domain code never re-reads credentials.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::identity::permission::Role;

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

            /// Render without the prefix.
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
    /// A durable user account.
    UserId,
    "usr",
    "user"
);
id_type!(
    /// A browser session.
    SessionId,
    "ses",
    "session"
);
id_type!(
    /// A personal access token.
    TokenId,
    "pat",
    "token"
);

/// How the principal was authenticated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalKind {
    /// Authenticated through a browser session cookie.
    Session,
    /// Authenticated through a personal access token.
    PersonalAccessToken,
    /// The configured static service token. Local, non-human, full-machine identity.
    Service,
    /// No credential was presented.
    Anonymous,
}

impl PrincipalKind {
    /// Whether this kind of principal represents a human user.
    pub fn is_human(&self) -> bool {
        matches!(
            self,
            PrincipalKind::Session | PrincipalKind::PersonalAccessToken
        )
    }
}

/// The identity attached to an in-flight request or background job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Principal {
    /// Stable identifier of the owning user.
    pub id: UserId,
    /// How the principal was authenticated.
    pub kind: PrincipalKind,
    /// Login email, when the principal maps to a user account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Human-readable name, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Roles granted to this principal. An empty set grants nothing.
    pub roles: BTreeSet<Role>,
    /// Scope names attached to a personal access token. Empty means "inherit the user's roles".
    #[serde(default)]
    pub scopes: BTreeSet<String>,
    /// Identifier of the token that authenticated this principal, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_id: Option<TokenId>,
}

impl Principal {
    /// The anonymous principal. It holds no roles, so it can never satisfy a permission check.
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

    /// A machine principal backed by the configured static service token.
    ///
    /// It is intentionally not a human: it has every role, but it is not tied to a user account,
    /// so ownership checks that require a real owner must reject it explicitly.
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

    /// The operator of a local, authentication-disabled deployment.
    ///
    /// When no credential system is configured there is no identity to resolve, but the
    /// caller is still the person who started the process: the documented local-first
    /// mode. It is a machine-trust principal (`Service` kind), so `can_own_resources()`
    /// stays false and the workspace owner remains `local-user` - the same owner every
    /// existing local record already uses.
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

    /// A user principal with the given roles.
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

    /// Whether this principal carries any role at all.
    pub fn is_authenticated(&self) -> bool {
        self.kind != PrincipalKind::Anonymous
    }

    /// Whether this principal can own user-scoped resources.
    ///
    /// The service principal authenticates the *machine*, not a person, so it must not silently
    /// become the owner of another user's data.
    pub fn can_own_resources(&self) -> bool {
        matches!(
            self.kind,
            PrincipalKind::Session | PrincipalKind::PersonalAccessToken
        )
    }

    /// Whether the principal has the given role.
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
