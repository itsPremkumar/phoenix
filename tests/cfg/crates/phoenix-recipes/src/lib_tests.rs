// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-recipes\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_recipe_round_trips_through_yaml() {
        let recipe = Recipe::from_content(
            "title: T\ndescription: D\nprompt: P\nparameters:\n  - key: k\n    input_type: string\n    requirement: required\n    description: d\n",
        )
        .expect("parses");
        let yaml = recipe.to_yaml().expect("serializes");
        let back = Recipe::from_content(&yaml).expect("parses");
        assert_eq!(recipe.title, back.title);
        assert_eq!(recipe.parameter_keys(), back.parameter_keys());
    }

    #[test]
    fn a_client_error_is_recognised() {
        assert!(RecipeError::Invalid("x".into()).is_client_error());
        assert!(!RecipeError::Io("x".into()).is_client_error());
    }
