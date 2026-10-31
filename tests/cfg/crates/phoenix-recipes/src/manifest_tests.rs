// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-recipes\src\manifest.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_minimal_recipe_parses() {
        let recipe = Recipe::from_content(
            r#"
title: Review the diff
description: Reviews a pull request
prompt: Review the diff and report the problems.
"#,
        )
        .expect("parses");
        assert_eq!(recipe.title, "Review the diff");
        assert_eq!(recipe.version, "1.0.0");
        assert!(recipe.instructions.is_none());
    }

    #[test]
    fn a_wrapped_recipe_is_unwrapped() {
        let recipe = Recipe::from_content(
            r#"
name: Code Review Assistant
recipe:
  title: Code Review Assistant
  description: Reviews code
  prompt: Review it
isGlobal: true
"#,
        )
        .expect("parses");
        assert_eq!(recipe.title, "Code Review Assistant");
    }

    #[test]
    fn the_goose_provider_alias_is_accepted() {
        let recipe = Recipe::from_content(
            r#"
title: T
description: D
prompt: P
settings:
  goose_provider: anthropic
  goose_model: claude-sonnet-4
"#,
        )
        .expect("parses");
        assert_eq!(recipe.provider(), Some("anthropic"));
        assert_eq!(recipe.model(), Some("claude-sonnet-4"));
    }

    #[test]
    fn a_json_recipe_parses() {
        let recipe = Recipe::from_content(
            r#"{"title":"T","description":"D","prompt":"P","parameters":[{"key":"k","input_type":"string","requirement":"required","description":"d"}]}"#,
        )
        .expect("parses");
        assert_eq!(recipe.parameter_keys(), vec!["k".to_string()]);
