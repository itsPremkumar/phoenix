// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\presets.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_research_preset_is_found_by_its_identifier() {
        let preset = preset("deep-research").unwrap();
        assert_eq!(preset.role, "researcher");
        assert_eq!(preset.max_steps, 150);
    }

    #[test]
    fn an_unknown_preset_is_not_found() {
        assert!(preset("nothing").is_none());
    }

    #[test]
    fn the_soul_carries_the_citation_guidelines() {
        let soul = DEEP_RESEARCH.soul_text();
        assert!(soul.contains("Rules:"));
        assert!(soul.contains("[S1], [S2]"));
    }

    #[test]
    fn the_budget_carries_the_expanded_turn_budget() {
        let budget = DEEP_RESEARCH.budget();
        assert_eq!(budget["max_steps"], json!(150));
        assert_eq!(budget["max_tool_calls"], json!(300));
    }

    #[test]
    fn plugin_contribution_preserves_the_existing_preset_contract() {
        let contribution = PresetExtension(DEEP_RESEARCH);
        let definition = phoenix_subagents::SubagentExtension::preset_definition(&contribution)
            .expect("preset contributes its public definition");
        assert_eq!(definition.id, DEEP_RESEARCH.id);
        assert_eq!(definition.role, DEEP_RESEARCH.role);
        assert_eq!(definition.soul, DEEP_RESEARCH.soul);
        assert_eq!(definition.max_steps, DEEP_RESEARCH.max_steps);
        assert_eq!(definition.guidelines.len(), DEEP_RESEARCH.guidelines.len());
        assert_eq!(definition.budget, DEEP_RESEARCH.budget());

        let registry = phoenix_subagents::SubagentExtensionRegistry::new();
        registry
            .register(std::sync::Arc::new(contribution))
            .expect("existing preset satisfies the extension contract");
        assert_eq!(
            registry.preset("deep-research").map(|preset| preset.max_steps),
            Some(DEEP_RESEARCH.max_steps)
        );
    }
