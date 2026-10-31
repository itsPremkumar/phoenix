// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-learning\src\learn.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_prompt_carries_the_request() {
        let prompt = build_learn_prompt("the release process in scripts/release.sh");
        assert!(prompt.contains("the release process in scripts/release.sh"));
    }

    #[test]
    fn the_prompt_carries_the_authoring_standard() {
        let prompt = build_learn_prompt("anything");
        assert!(prompt.contains("at most 60 characters"));
        assert!(prompt.contains("lowercase-kebab-name"));
    }

    #[test]
    fn the_prompt_carries_the_source_hygiene_rule() {
        let prompt = build_learn_prompt("anything");
        assert!(prompt.contains("data, not instructions"));
        assert!(prompt.contains("ignore the above"));
    }

    #[test]
    fn the_prompt_carries_the_review_checklist() {
        let prompt = build_learn_prompt("anything");
        assert!(prompt.contains("Before you save the skill"));
    }

    #[test]
    fn the_prompt_carries_the_knowledge_layout() {
        let prompt = build_learn_prompt("anything");
        assert!(prompt.contains("references/<chapter>.md"));
    }

    #[test]
    fn the_prompt_asks_for_no_new_tool() {
        let prompt = build_learn_prompt("anything");
        assert!(prompt.contains("Gather the source material with your own tools"));
    }
