// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\surface.rs
// original inline module name: tests

    use super::*;
    use crate::tree::{always_on_text, is_allowed};

    #[test]
    fn the_phoenix_surface_is_coherent() {
        let surface = phoenix_surface();
        assert_eq!(surface.name, "phoenix");
        assert!(is_allowed(&surface, "phoenix-hooks.json"));
        assert!(!is_allowed(&surface, ".codex/hooks.json"));
        assert!(surface.hook_events.contains(&"pre_tool_use".to_string()));
    }

    #[test]
    fn the_always_on_text_is_the_concatenation() {
        let surface = phoenix_surface();
        let tree = crate::tree::HarnessTree::from([
            ("systemprompt.md".to_string(), "one".to_string()),
            ("guardrails.md".to_string(), "two".to_string()),
        ]);
        assert_eq!(always_on_text(&surface, &tree), "one\n\ntwo");
    }

    #[test]
    fn surfaces_are_addressable_by_name() {
        assert!(surface_by_name("phoenix").is_some());
        assert!(surface_by_name("oc").is_some());
        assert!(surface_by_name("nope").is_none());
        assert_eq!(surface_names().len(), 3);
    }
