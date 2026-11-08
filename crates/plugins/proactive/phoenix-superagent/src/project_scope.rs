//! D3 multi-project scope identity (plan §5.D D3).
//!
//! A superagent instance serves many projects — `Workspace → Projects →
//! Sources → Threads` — and every durable record carries `workspace` +
//! `project` keys stamped at the storage boundary
//! (`storage::repository::scoped_record` for the superagent tables,
//! `durable_store::DurableStore::content` for the effect queue and the outbox
//! receipts). This module is the shared identity type for that pair, so
//! configuration, host composition and tests agree on one spelling of "which
//! project is this record for".
//!
//! Naming convention: workspace and project identifiers are **lowercase-kebab**
//! (`team-platform`, `proj-alpha`). The convention is deliberately *not*
//! enforced by [`ProjectScope::validate`] — existing deployments may carry the
//! host's canonical project IDs (which also allow `_` and uppercase) and
//! everything must keep compiling and validating unchanged — but new
//! deployments should prefer [`ProjectScope::is_canonical_kebab`] at their
//! composition boundary.

use serde::{Deserialize, Serialize};

/// The compatibility scope value shared by every unscoped record (plan §5.D
/// D3: "schema columns from day one"). Records written before multi-project
/// scoping — and every record of a deployment that has not opted into named
/// projects — are stamped `workspace = "local"`, `project = "local"`, and a
/// project-scoped reader never sees them: the unique indexes and every
/// repository read filter on the derived `scope_id`.
pub const LOCAL: &str = "local";

/// The default `workspace` key; see [`LOCAL`].
pub const DEFAULT_WORKSPACE: &str = LOCAL;

/// The default `project` key; see [`LOCAL`].
pub const DEFAULT_PROJECT: &str = LOCAL;

/// Upper bound for both identifiers, mirroring
/// [`crate::engine::runtime::RuntimeScope::validate`].
pub const MAX_SCOPE_LEN: usize = 128;

/// The workspace/project half of a runtime scope: which project's policies,
/// rules, allowed lists, prompt sets and execution roots a record belongs to
/// (plan §5.D D3). The owner is deployment-specific and deliberately not part
/// of this pair — see [`ProjectScope::runtime_scope`].
///
/// A `const DEFAULT` instance is impossible for `String` fields on stable
/// Rust, so the compatibility scope is carried by [`Default::default`] (and
/// [`ProjectScope::local`]) plus the [`DEFAULT_WORKSPACE`]/[`DEFAULT_PROJECT`]
/// string consts.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectScope {
    /// Workspace the project lives in (`"local"` until multi-workspace
    /// scoping lands).
    pub workspace: String,
    /// Project key: the canonical Phoenix project identifier.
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
    /// Build a scope from explicit keys.
    pub fn new(workspace: impl Into<String>, project: impl Into<String>) -> Self {
        Self {
            workspace: workspace.into(),
            project: project.into(),
        }
    }

    /// The compatibility scope (`local`/`local`) every record written without
    /// an explicit project is stamped with. Identical to
    /// [`Default::default`]; the named constructor documents intent at call
    /// sites.
    pub fn local() -> Self {
        Self::default()
    }

    /// Whether this is the unscoped compatibility scope (`local`/`local`).
    pub fn is_local(&self) -> bool {
        self.workspace == DEFAULT_WORKSPACE && self.project == DEFAULT_PROJECT
    }

    /// Validity of both identifiers: 1..=[`MAX_SCOPE_LEN`] non-control bytes
    /// and no blank-only value, matching the runtime scope's rules. This is
    /// the *validity* floor; the lowercase-kebab *convention* is checked
    /// separately by [`Self::is_canonical_kebab`].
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

    /// Whether both identifiers follow the documented lowercase-kebab
    /// convention: lowercase ASCII alphanumerics in hyphen-separated segments
    /// with no empty segment (`team-platform`, `proj-alpha` — never
    /// `-leading`, `trailing-`, `a--b` or `Mixed_Case`). A convention, not a
    /// validity rule: [`Self::validate`] stays compatible with the host's
    /// canonical project IDs, which also allow `_`.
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

    /// Expand to a full runtime scope under the given owner, ready for
    /// `SuperagentRepository::for_scope`.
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
        // ... while still valid: the host's canonical project IDs also allow
        // `_`, and existing deployments must keep validating.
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
