//! Declarative, parameterized agent recipes for Phoenix.
//!
//! A **recipe** is a versioned, human-editable description of a repeatable agent job. It is
//! the *source* a workflow plan is generated from — Phoenix's workflow engine executes a
//! plan graph, and a recipe is the portable way to describe how to build and run one.
//!
//! ```text
//! title: Review the pull request
//! description: Finds correctness problems in a diff and reports them with evidence.
//!
//! instructions: |
//!   ## Step 1: Read the diff
//!   Use `fs_read` and `fs_grep` to understand what changed.
//!
//!   ## Step 2: Report the problems
//!   For each problem, name the file, the line and the reason.
//!
//! parameters:
//!   - key: base
//!     input_type: string
//!     requirement: required
//!     description: The branch to compare against.
//!
//! settings:
//!   model: claude-sonnet-4-20250514
//!
//! retry:
//!   max_retries: 2
//!   checks:
//!     - type: shell
//!       command: test -f report.md
//! ```
//!
//! The pieces:
//!
//! * [`manifest::Recipe`] — the on-disk schema.
//! * [`template`] — the safe template engine: `{{ parameter }}`, conditionals, loops and a
//!   directory-sandboxed `{% include %}`.
//! * [`validate`] — the rules that make a recipe runnable, and the warnings that make a
//!   suspicious recipe visible.
//! * [`params`] — parameter resolution: supplied value, then default, then the operator.
//! * [`loader`] — finding, reading and writing recipe files.
//! * [`plan`] — compiling a recipe into an executable plan graph.
//! * [`schema`] — the bounded JSON Schema validator used for a recipe's structured output.
//!
//! Everything here is provider-agnostic and side-effect free: loading, validating and
//! compiling a recipe never touches the network, never runs a command and never writes
//! anything.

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

/// The failures a recipe operation can produce.
#[derive(Debug, thiserror::Error)]
pub enum RecipeError {
    /// The file could not be parsed.
    #[error("invalid recipe: {0}")]
    Parse(String),

    /// The recipe is well-formed but not runnable.
    #[error("invalid recipe: {0}")]
    Invalid(String),

    /// The template could not be rendered.
    #[error("template error: {0}")]
    Template(String),

    /// A required parameter had no value.
    #[error("missing required parameters: {0:?}")]
    MissingParameters(Vec<String>),

    /// The recipe could not be found.
    #[error("{0}")]
    NotFound(String),

    /// The file could not be read or written.
    #[error("{0}")]
    Io(String),
}

impl RecipeError {
    /// Whether the failure is the caller's fault rather than the system's.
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
