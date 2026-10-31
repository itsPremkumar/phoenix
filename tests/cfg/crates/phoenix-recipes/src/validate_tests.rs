// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-recipes\src\validate.rs
// original inline module name: tests

    use super::*;

    fn recipe_yaml(body: &str) -> String {
        format!("title: T\ndescription: D\n{body}")
    }

    #[test]
    fn a_recipe_without_a_prompt_is_refused() {
        let recipe = Recipe::from_content("title: T\ndescription: D\n").expect("parses");
        let report = validate_recipe(&recipe);
        assert!(!report.is_valid());
        assert!(report.error_text().contains("`instructions` or `prompt`"));
    }

    #[test]
    fn an_optional_parameter_without_a_default_is_refused() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "prompt: do {{ thing }}\nparameters:\n  - key: thing\n    input_type: string\n    requirement: optional\n    description: d\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(!report.is_valid());
        assert!(report.error_text().contains("no default value"));
