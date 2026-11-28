use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserModelPreference {
    pub user_id: String,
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSelectionPolicy {
    #[serde(default)]
    pub selectable: BTreeSet<String>,
    /// Adapter: the resolved id from `Config::default_model_id()`, never a
    /// second source of truth and never re-resolved here.
    #[serde(default)]
    pub default_model: Option<String>,
}

impl ModelSelectionPolicy {
    /// Build a policy from operator config. The default is the one resolved id;
    /// this type does not resolve aliases or invent fallbacks of its own.
    pub fn from_config(
        config: &phoenix_config::Config,
        selectable: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            selectable: selectable.into_iter().collect(),
            default_model: config.default_model_id().map(str::to_string),
        }
    }

    pub fn unrestricted() -> Self {
        Self::default()
    }

    pub fn restricted(selectable: impl IntoIterator<Item = String>) -> Self {
        Self {
            selectable: selectable.into_iter().collect(),
            default_model: None,
        }
    }

    pub fn allows(&self, model_id: &str) -> bool {
        self.selectable.is_empty() || self.selectable.contains(model_id)
    }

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionError {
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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPreferences {
    preferences: Vec<UserModelPreference>,
}

impl ModelPreferences {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, preference: UserModelPreference) {
        self.preferences
            .retain(|existing| existing.user_id != preference.user_id);
        self.preferences.push(preference);
    }

    pub fn get(&self, user_id: &str) -> Option<&UserModelPreference> {
        self.preferences
            .iter()
            .find(|preference| preference.user_id == user_id)
    }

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

    #[test]
    fn a_config_built_policy_carries_the_resolved_default_id() {
        let config = phoenix_config::Config {
            default_model: Some("chat".into()),
            models: vec![phoenix_config::ModelConfig {
                id: "canonical-chat".into(),
                aliases: vec!["chat".into()],
                ..phoenix_config::ModelConfig::default()
            }],
            ..phoenix_config::Config::default()
        };
        let policy = ModelSelectionPolicy::from_config(&config, ["canonical-chat".to_string()]);
        assert_eq!(policy.resolve(None).unwrap(), Some("canonical-chat"));
    }
}
