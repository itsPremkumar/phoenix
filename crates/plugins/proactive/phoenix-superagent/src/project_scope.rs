use serde::{Deserialize, Serialize};

pub const LOCAL: &str = "local";

pub const DEFAULT_WORKSPACE: &str = LOCAL;

pub const DEFAULT_PROJECT: &str = LOCAL;

pub const MAX_SCOPE_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectScope {
    pub workspace: String,
    pub project: String,
}

impl Default for ProjectScope {
    fn default() -> Self {
        Self {
            workspace: DEFAULT_WORKSPACE.into(),
            project: DEFAULT_PROJECT.into(),
        }
    }
}

impl ProjectScope {
    pub fn new(workspace: impl Into<String>, project: impl Into<String>) -> Self {
        Self {
            workspace: workspace.into(),
            project: project.into(),
        }
    }

    pub fn local() -> Self {
        Self::default()
    }

    pub fn is_local(&self) -> bool {
        self.workspace == DEFAULT_WORKSPACE && self.project == DEFAULT_PROJECT
    }

    pub fn validate(&self) -> Result<(), String> {
        for (role, value) in [("workspace", &self.workspace), ("project", &self.project)] {
            if value.trim().is_empty()
                || value.len() > MAX_SCOPE_LEN
                || value.chars().any(char::is_control)
            {
                return Err(format!(
                    "scope {role} must contain 1..={MAX_SCOPE_LEN} non-control, non-blank bytes"
                ));
            }
        }
        Ok(())
    }

    pub fn is_canonical_kebab(&self) -> bool {
        [&self.workspace, &self.project].into_iter().all(|value| {
            !value.is_empty()
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
                && !value.starts_with('-')
                && !value.ends_with('-')
                && !value.contains("--")
        })
    }

    pub fn runtime_scope(
        &self,
        owner_id: impl Into<String>,
    ) -> crate::engine::runtime::RuntimeScope {
        crate::engine::runtime::RuntimeScope {
            owner_id: owner_id.into(),
            workspace: self.workspace.clone(),
            project: self.project.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_scope_is_the_local_compatibility_scope() {
        assert_eq!(ProjectScope::default(), ProjectScope::local());
        assert_eq!(ProjectScope::default().workspace, "local");
        assert_eq!(ProjectScope::default().project, "local");
        assert!(ProjectScope::default().is_local());
        assert!(!ProjectScope::new("local", "proj-alpha").is_local());
        assert!(!ProjectScope::new("team-ws", "local").is_local());
    }

    #[test]
    fn scope_deserializes_from_configs_written_before_it_existed() {
        let scope: ProjectScope = serde_json::from_str("{}").expect("legacy scope");
        assert_eq!(scope, ProjectScope::local());
        let back: ProjectScope =
            serde_json::from_value(serde_json::to_value(&scope).unwrap()).unwrap();
        assert_eq!(back, scope);
    }

    #[test]
    fn blank_overlong_and_control_identifiers_are_refused() {
        ProjectScope::new("team-ws", "proj-alpha")
            .validate()
            .unwrap();
        ProjectScope::local().validate().unwrap();
        for (workspace, project) in [
            ("", "proj"),
            ("  ", "proj"),
            ("ws", ""),
            ("ws", "\t"),
            ("a".repeat(MAX_SCOPE_LEN + 1).as_str(), "proj"),
            ("ws", "a".repeat(MAX_SCOPE_LEN + 1).as_str()),
            ("ws", "bad\nname"),
        ] {
            let scope = ProjectScope::new(workspace, project);
            assert!(scope.validate().is_err(), "{scope:?}");
        }
    }

    #[test]
    fn lowercase_kebab_is_the_documented_convention_not_a_validity_rule() {
        assert!(ProjectScope::new("team-platform", "proj-alpha").is_canonical_kebab());
        assert!(ProjectScope::new("ws2", "a1").is_canonical_kebab());
        for bad in ["-lead", "trail-", "dou--ble", "Under_Score", "MixedCase"] {
            assert!(
                !ProjectScope::new(bad, "proj").is_canonical_kebab(),
                "{bad}"
            );
        }
        ProjectScope::new("Under_Score", "proj").validate().unwrap();
    }

    #[test]
    fn runtime_scope_expansion_carries_the_owner_and_validates() {
        let scope = ProjectScope::new("team-ws", "proj-alpha");
        let runtime = scope.runtime_scope("alice");
        assert_eq!(
            runtime,
            crate::engine::runtime::RuntimeScope {
                owner_id: "alice".into(),
                workspace: "team-ws".into(),
                project: "proj-alpha".into(),
            }
        );
        runtime.validate().unwrap();
    }
}
