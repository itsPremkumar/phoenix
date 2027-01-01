use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::identity::permission::Role;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid {kind} identifier: {value}")]
pub struct IdParseError {
    pub kind: &'static str,
    pub value: String,
}

phoenix_core::id_type!(UserId, "usr", "user", IdParseError);
phoenix_core::id_type!(SessionId, "ses", "session", IdParseError);
phoenix_core::id_type!(TokenId, "pat", "token", IdParseError);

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
        assert_eq!(
            "not-a-uuid".parse::<UserId>(),
            Err(IdParseError {
                kind: "user",
                value: "not-a-uuid".to_string(),
            })
        );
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
