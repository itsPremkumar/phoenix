// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-recipes\src\params.rs
// original inline module name: tests

    use super::*;

    fn recipe_with(body: &str) -> Recipe {
        Recipe::from_content(&format!("title: T\ndescription: D\n{body}")).expect("parses")
    }

    #[test]
    fn a_supplied_value_wins() {
        let recipe = recipe_with(
            "prompt: hi {{ name }}\nparameters:\n  - key: name\n    input_type: string\n    requirement: required\n    description: d\n",
        );
        let resolved = resolve_parameters(&recipe, &[("name".into(), "bob".into())], None, None)
            .expect("resolves");
        assert_eq!(resolved.get("name"), Some(&Value::String("bob".into())));
