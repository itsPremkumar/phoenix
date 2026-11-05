//! Specialist roles: what a subagent focuses on, and what that focus may touch.
//!
//! A role is task focus (`general`, `researcher`, `planner`, `architect`,
//! `coder`, `reviewer`, `tester`), never a permission grant. A role contributes
//! a prompt focus and an optional toolset *preference*; the host intersects the
//! preference with the parent's toolsets, so a role can narrow a child but can
//! never widen one — the no-widening rule the platform document fixes for bots,
//! roles and modes alike.
//!
//! [`SpecialistRoleProvider`] is the contribution port; [`BuiltInRoles`] is the
//! linked default panel.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::registry::Named;

/// One specialist role, fully owned and serializable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleSpec {
    /// The stable identifier, e.g. `reviewer`.
    pub id: String,
    /// What the role focuses on; shown in pickers, never sent to the model.
    pub description: String,
    /// The bounded prompt focus the role adds to a child's instructions.
    pub prompt_focus: String,
    /// The toolsets the role prefers. Empty means no preference: the child runs
    /// on its parent's toolsets. The host narrows this to what the parent has.
    #[serde(default)]
    pub preferred_toolsets: Vec<String>,
}

impl RoleSpec {
    /// A role from its parts.
    pub fn new(
        id: impl Into<String>,
        description: impl Into<String>,
        prompt_focus: impl Into<String>,
        preferred_toolsets: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            description: description.into(),
            prompt_focus: prompt_focus.into(),
            preferred_toolsets,
        }
    }
}

impl Named for RoleSpec {
    fn name(&self) -> &str {
        &self.id
    }
}

/// The contribution port for roles. Implementations must be deterministic for a
/// given configuration, for the same prompt-cache reason presets are.
#[async_trait]
pub trait SpecialistRoleProvider: Send + Sync {
    /// Every role this provider contributes, in display order.
    fn roles(&self) -> Vec<RoleSpec>;

    /// The provider's stable short name, for inventory and diagnostics.
    fn provider_name(&self) -> &str {
        "roles"
    }
}

/// The seven specialist roles the platform document names, with bounded focuses.
pub struct BuiltInRoles;

impl BuiltInRoles {
    /// The unrestricted generalist: the default when no role is named.
    pub fn general() -> RoleSpec {
        RoleSpec::new(
            "general",
            "The generalist: any task, no focus constraints.",
            "Handle the task as stated; no special focus.",
            Vec::new(),
        )
    }

    pub fn researcher() -> RoleSpec {
        RoleSpec::new(
            "researcher",
            "Gathers evidence and reports what was and was not found.",
            "Gather the evidence first; report what you could not find as explicitly as what you found.",
            Vec::new(),
        )
    }

    pub fn planner() -> RoleSpec {
        RoleSpec::new(
            "planner",
            "Turns goals into dependency-ordered, verifiable plans.",
            "Plan before acting; keep every step verifiable and dependencies explicit.",
            Vec::new(),
        )
    }

    pub fn architect() -> RoleSpec {
        RoleSpec::new(
            "architect",
            "Designs structure and boundaries before code is written.",
            "Design structure and boundaries; justify each by a constraint, not taste.",
            Vec::new(),
        )
    }

    pub fn coder() -> RoleSpec {
        RoleSpec::new(
            "coder",
            "Implements one bounded change and reports exactly what changed.",
            "Implement exactly what is named; match the surrounding style; report every touched file.",
            vec!["fs".into(), "process".into(), "code".into()],
        )
    }

    pub fn reviewer() -> RoleSpec {
        RoleSpec::new(
            "reviewer",
            "Judges work on evidence; separates blocking from advisory findings.",
            "Judge on evidence only; separate blocking issues from suggestions.",
            vec!["fs".into(), "code".into()],
        )
    }

    pub fn tester() -> RoleSpec {
        RoleSpec::new(
            "tester",
            "Exercises a change and reports what was proven and what was not.",
            "Exercise the change; report pass/fail per check; never assume an untested path is fine.",
            vec!["fs".into(), "process".into(), "code".into()],
        )
    }

    /// The whole built-in role panel, in display order.
    pub fn all() -> Vec<RoleSpec> {
        vec![
            Self::general(),
            Self::researcher(),
            Self::planner(),
            Self::architect(),
            Self::coder(),
            Self::reviewer(),
            Self::tester(),
        ]
    }
}

#[async_trait]
impl SpecialistRoleProvider for BuiltInRoles {
    fn roles(&self) -> Vec<RoleSpec> {
        Self::all()
    }

    fn provider_name(&self) -> &str {
        "builtin"
    }
}

/// The toolsets a child actually runs on: the parent's toolsets narrowed by the
/// role preference and the request. Empty parent toolsets mean "the parent's
/// full set", which the runtime resolves before calling this; here `parent` is
/// the concrete set the child would inherit.
///
/// The rule is narrowing only: every contributed list intersects; nothing adds.
pub fn narrow_toolsets(
    parent: &[String],
    role: Option<&RoleSpec>,
    request: &[String],
) -> Vec<String> {
    let mut allowed: Vec<String> = parent.to_vec();
    if let Some(role) = role {
        if !role.preferred_toolsets.is_empty() {
            allowed.retain(|toolset| role.preferred_toolsets.contains(toolset));
        }
    }
    if !request.is_empty() {
        allowed.retain(|toolset| request.contains(toolset));
    }
    allowed.sort();
    allowed.dedup();
    allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_panel_has_exactly_the_platform_roles() {
        let roles = BuiltInRoles::all();
        let ids: Vec<&str> = roles.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "general",
                "researcher",
                "planner",
                "architect",
                "coder",
                "reviewer",
                "tester"
            ]
        );
    }

    #[test]
    fn roles_carry_unique_ids_and_a_focus() {
        let mut ids: Vec<String> = BuiltInRoles::all().into_iter().map(|r| r.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 7);
        for role in BuiltInRoles::all() {
            assert!(
                !role.prompt_focus.trim().is_empty(),
                "{} has a focus",
                role.id
            );
        }
    }

    #[test]
    fn toolset_narrowing_never_widens() {
        let parent = set(&["fs", "process", "code", "browser"]);
        // No role, no request: the parent's set, unchanged.
        assert_eq!(
            narrow_toolsets(&parent, None, &[]),
            vec![
                "browser".to_string(),
                "code".to_string(),
                "fs".to_string(),
                "process".to_string()
            ]
        );

        // A role preference narrows.
        let reviewer = BuiltInRoles::reviewer();
        assert_eq!(
            narrow_toolsets(&parent, Some(&reviewer), &[]),
            set(&["code", "fs"])
        );

        // A request narrows further.
        assert_eq!(
            narrow_toolsets(&parent, Some(&reviewer), &set(&["fs"])),
            set(&["fs"])
        );

        // A request naming an unheld toolset cannot conjure it.
        assert!(narrow_toolsets(&parent, None, &set(&["shell-root"])).is_empty());

        // A role with no preference leaves the parent's set alone.
        assert_eq!(
            narrow_toolsets(&parent, Some(&BuiltInRoles::general()), &[]),
            vec![
                "browser".to_string(),
                "code".to_string(),
                "fs".to_string(),
                "process".to_string()
            ]
        );
    }

    #[tokio::test]
    async fn the_builtin_provider_serves_the_whole_panel() {
        let provider = BuiltInRoles;
        assert_eq!(provider.provider_name(), "builtin");
        assert_eq!(provider.roles().len(), 7);
    }
}
