//! Per-user model selection.
//!
//! A user's model choice has to follow them. The same person asks a question in the
//! CLI, in the web workspace and in a scheduled automation, and it should be the same
//! model in all three — otherwise the operator is paying for a different model in
//! each surface and getting subtly different behaviour in each.
//!
//! Two things make that work:
//!
//! * A **preference** records the user's choice, and it is carried with the request
//!   rather than looked up at the last moment. A request that arrives without a
//!   preference falls back rather than guessing.
//! * A **selection policy** bounds what a user may choose. The operator decides which
//!   models exist; the user decides which of them they want. A preference for a model
//!   the policy does not allow is *refused*, not silently redirected, because a silent
//!   redirect is a lie about what the user asked for.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// A user's chosen model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserModelPreference {
    /// The user the preference belongs to.
    pub user_id: String,
    /// The model they chose.
    pub model_id: String,
}

impl UserModelPreference {
    pub fn new(user_id: impl Into<String>, model_id: impl Into<String>) -> Self {
        Self {
            user_id: user_id.into(),
            model_id: model_id.into(),
        }
    }
}

/// What a user is allowed to choose.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSelectionPolicy {
    /// The models a user may choose. An empty list means "any model the
    /// installation has".
    #[serde(default)]
    pub selectable: BTreeSet<String>,
    /// The model a user gets when they have not chosen one.
    #[serde(default)]
    pub default_model: Option<String>,
}

impl ModelSelectionPolicy {
    /// A policy that lets the user choose anything.
    pub fn unrestricted() -> Self {
        Self::default()
    }

    /// A policy that lets the user choose only these models.
    pub fn restricted(selectable: impl IntoIterator<Item = String>) -> Self {
        Self {
            selectable: selectable.into_iter().collect(),
            default_model: None,
        }
    }

    /// Whether a model may be chosen.
    pub fn allows(&self, model_id: &str) -> bool {
        self.selectable.is_empty() || self.selectable.contains(model_id)
    }

    /// The model a user gets, given their preference.
    ///
    /// The order is: the user's preference if the policy allows it, then the policy's
    /// default, then nothing. A preference the policy forbids is *not* silently
    /// replaced: it is refused, and the caller decides what to do about it.
    pub fn resolve<'a>(
        &'a self,
        preference: Option<&'a UserModelPreference>,
    ) -> Result<Option<&'a str>, SelectionError> {
        if let Some(preference) = preference {
            if !self.allows(&preference.model_id) {
                return Err(SelectionError::NotAllowed {
                    model_id: preference.model_id.clone(),
                });
            }
            return Ok(Some(&preference.model_id));
        }
        Ok(self.default_model.as_deref())
    }
}

/// Why a preference was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionError {
    /// The model is not one a user may choose.
    NotAllowed { model_id: String },
}

impl std::fmt::Display for SelectionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SelectionError::NotAllowed { model_id } => {
                write!(formatter, "the model `{model_id}` is not selectable")
            }
        }
    }
}

impl std::error::Error for SelectionError {}

/// The preferences of every user who has chosen a model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPreferences {
    preferences: Vec<UserModelPreference>,
}

impl ModelPreferences {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a user's choice.
    ///
    /// A second choice by the same user replaces the first. A preference list with two
    /// entries for one user is a list where the winner depends on the iteration order.
    pub fn set(&mut self, preference: UserModelPreference) {
        self.preferences
            .retain(|existing| existing.user_id != preference.user_id);
        self.preferences.push(preference);
    }

    /// A user's choice.
    pub fn get(&self, user_id: &str) -> Option<&UserModelPreference> {
        self.preferences
            .iter()
            .find(|preference| preference.user_id == user_id)
    }

    /// Every recorded preference.
    pub fn all(&self) -> &[UserModelPreference] {
        &self.preferences
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preference_follows_its_user() {
        let mut preferences = ModelPreferences::new();
        preferences.set(UserModelPreference::new("user-1", "the-good-model"));
        assert_eq!(
            preferences.get("user-1").map(|p| p.model_id.as_str()),
            Some("the-good-model")
        );
        assert!(preferences.get("user-2").is_none());
    }

    #[test]
    fn a_second_choice_replaces_the_first() {
        let mut preferences = ModelPreferences::new();
        preferences.set(UserModelPreference::new("user-1", "first"));
        preferences.set(UserModelPreference::new("user-1", "second"));
        assert_eq!(preferences.all().len(), 1);
        assert_eq!(preferences.get("user-1").unwrap().model_id, "second");
    }

    #[test]
    fn an_unrestricted_policy_allows_anything() {
        let policy = ModelSelectionPolicy::unrestricted();
        assert!(policy.allows("anything"));
        assert_eq!(
            policy
                .resolve(Some(&UserModelPreference::new("u", "anything")))
                .unwrap(),
            Some("anything")
        );
    }

    #[test]
    fn a_restricted_policy_refuses_a_model_the_user_may_not_choose() {
        let policy = ModelSelectionPolicy::restricted(["allowed-model".to_string()]);
        assert!(policy.allows("allowed-model"));
        assert!(!policy.allows("forbidden-model"));
        // The refusal is an error, not a silent redirect.
        let error = policy
            .resolve(Some(&UserModelPreference::new("u", "forbidden-model")))
            .unwrap_err();
        assert_eq!(
            error,
            SelectionError::NotAllowed {
                model_id: "forbidden-model".to_string()
            }
        );
    }

    #[test]
    fn a_user_without_a_preference_gets_the_default() {
        let policy = ModelSelectionPolicy {
            selectable: ["a".to_string()].into_iter().collect(),
            default_model: Some("a".to_string()),
        };
        assert_eq!(policy.resolve(None).unwrap(), Some("a"));
    }

    #[test]
    fn a_user_without_a_preference_and_without_a_default_gets_nothing() {
        let policy = ModelSelectionPolicy::unrestricted();
        assert_eq!(policy.resolve(None).unwrap(), None);
    }
}
