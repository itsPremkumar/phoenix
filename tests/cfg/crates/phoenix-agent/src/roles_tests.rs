// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\roles.rs
// original inline module name: tests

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
        assert_eq!(registry.list(Some(phoenix_subagents::SubagentExtensionKind::Role)).len(), 7);
    }
