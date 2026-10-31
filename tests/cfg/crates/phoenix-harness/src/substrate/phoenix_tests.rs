// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\substrate\phoenix.rs
// original inline module name: tests

    use super::*;
    use crate::tree::HarnessTree;

    fn substrate() -> PhoenixSubstrate {
        let config = Config::default();
        let store = Arc::new(Store::new(Path::new(":memory:")).expect("a store"));
        let registry = phoenix_models::ModelRegistry::build(&[], &[]);
        PhoenixSubstrate::new(
            config,
            store,
            ModelRouter::new(Vec::new(), registry, None, None),
            std::env::temp_dir().join("phoenix-harness-test"),
        )
    }

    #[test]
    fn the_system_prompt_carries_the_always_on_text_and_the_skill_index() {
        let substrate = substrate();
        let tree = HarnessTree::from([
            (
                "systemprompt.md".to_string(),
                "You are Phoenix.".to_string(),
            ),
            (
                "skills/doc_review/SKILL.md".to_string(),
                "---\nname: doc_review\ndescription: Review a document\n---\nBody".to_string(),
            ),
        ]);
        let prompt = substrate.compose_system_prompt(&tree);
        assert!(prompt.contains("You are Phoenix."));
        assert!(prompt.contains("AVAILABLE SKILLS"));
        assert!(prompt.contains("doc_review"));
    }

    #[test]
    fn the_hooks_of_a_tree_are_read() {
        let substrate = substrate();
        let tree = HarnessTree::from([(
            "phoenix-hooks.json".to_string(),
            "{\"hooks\": [{\"event\": \"pre_tool_use\", \"command\": \"echo hi\"}]}".to_string(),
        )]);
        let hooks = substrate.hooks_of(&tree);
        assert_eq!(hooks.len(), 1);
        assert_eq!(hooks[0].command, "echo hi");
