//! Plugin contributions for the specialist roles already understood by Phoenix.
//!
//! The canonical role vocabulary remains in `phoenix-core` for persisted/API compatibility.
//! These adapters make its focus instructions discoverable and lifecycle-managed without
//! turning a role into a permission or tool grant.

#[derive(Debug, Clone, Copy)]
pub struct SpecialistRoleExtension(pub phoenix_core::SpecialistRole);

impl SpecialistRoleExtension {
    pub const BUILT_INS: &'static [phoenix_core::SpecialistRole] = &[
        phoenix_core::SpecialistRole::General,
        phoenix_core::SpecialistRole::Researcher,
        phoenix_core::SpecialistRole::Planner,
        phoenix_core::SpecialistRole::Architect,
        phoenix_core::SpecialistRole::Coder,
        phoenix_core::SpecialistRole::Reviewer,
        phoenix_core::SpecialistRole::Tester,
    ];

    fn display_name(self) -> &'static str {
        match self.0 {
            phoenix_core::SpecialistRole::General => "General",
            phoenix_core::SpecialistRole::Researcher => "Researcher",
            phoenix_core::SpecialistRole::Planner => "Planner",
            phoenix_core::SpecialistRole::Architect => "Architect",
            phoenix_core::SpecialistRole::Coder => "Coder",
            phoenix_core::SpecialistRole::Reviewer => "Reviewer",
            phoenix_core::SpecialistRole::Tester => "Tester",
        }
    }
}

#[async_trait::async_trait]
impl phoenix_subagents::SubagentExtension for SpecialistRoleExtension {
    fn kind(&self) -> phoenix_subagents::SubagentExtensionKind {
        phoenix_subagents::SubagentExtensionKind::Role
    }

    fn id(&self) -> &str {
        self.0.as_str()
    }

    fn description(&self) -> &str {
        self.0.instruction()
    }

    fn role_definition(&self) -> Option<phoenix_subagents::SubagentRoleDefinition> {
        Some(phoenix_subagents::SubagentRoleDefinition {
            id: self.0.as_str().into(),
            display_name: self.display_name().into(),
            description: format!("{} specialist focus", self.display_name()),
            instruction: self.0.instruction().into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_role_contributions_preserve_the_core_vocabulary_and_focus() {
        let registry = phoenix_subagents::SubagentExtensionRegistry::new();
        for role in SpecialistRoleExtension::BUILT_INS {
            let extension = SpecialistRoleExtension(*role);
            let definition = phoenix_subagents::SubagentExtension::role_definition(&extension)
                .expect("role contribution provides its definition");
            assert_eq!(definition.id, role.as_str());
            assert_eq!(definition.instruction, role.instruction());
            registry
                .register(std::sync::Arc::new(extension))
                .expect("built-in roles satisfy the extension contract");
        }
        assert_eq!(
            registry
                .list(Some(phoenix_subagents::SubagentExtensionKind::Role))
                .len(),
            7
        );
    }
}
