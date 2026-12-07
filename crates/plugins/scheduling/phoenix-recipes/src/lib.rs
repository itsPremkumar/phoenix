#![forbid(unsafe_code)]
pub mod loader;
pub mod manifest;
pub mod params;
pub mod plan;
pub mod schema;
pub mod template;
pub mod validate;

pub use loader::{
    find_recipe_file, list_recipes, load_recipe, load_recipe_verbatim, read_recipe_file,
    save_recipe, search_directories, RecipeFile, RecipeSummary,
};
pub use manifest::{
    ParameterInputType, ParameterRequirement, Recipe, RecipeAuthor, RecipeExtension, RecipeOutput,
    RecipeParameter, RecipeResponse, RecipeSettings, RecipeStep, RetryConfig, SubRecipe,
    SuccessCheck, RECIPE_DIR_PARAM, RECIPE_FILE_EXTENSIONS,
};
pub use params::{build_recipe, resolve_parameters, ResolvedParameters};
pub use plan::{PlanSettings, PlanStep, RecipePlan};
pub use validate::{validate_recipe, validate_recipe_text, ValidationReport};

#[derive(Debug, thiserror::Error)]
pub enum RecipeError {
    #[error("invalid recipe: {0}")]
    Parse(String),

    #[error("invalid recipe: {0}")]
    Invalid(String),

    #[error("template error: {0}")]
    Template(String),

    #[error("missing required parameters: {0:?}")]
    MissingParameters(Vec<String>),

    #[error("{0}")]
    NotFound(String),

    #[error("{0}")]
    Io(String),
}

impl RecipeError {
    pub fn is_client_error(&self) -> bool {
        matches!(
            self,
            RecipeError::Parse(_)
                | RecipeError::Invalid(_)
                | RecipeError::Template(_)
                | RecipeError::MissingParameters(_)
                | RecipeError::NotFound(_)
        )
    }
}

#[cfg(test)]
mod tests {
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
}
