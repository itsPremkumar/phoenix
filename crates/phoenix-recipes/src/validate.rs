//! Recipe validation.
//!
//! Validation is the gate between "a file on disk" and "a recipe Phoenix will run". It is
//! deliberately *strict about the things that would change what the agent does* and *lenient
//! about the things that would only produce noise*:
//!
//! * A recipe with no `instructions` and no `prompt` is refused: the agent would have
//!   nothing to do.
//! * A parameter that is declared but never referenced is refused, and a template variable
//!   with no declared parameter is refused. Either way the author and the template disagree,
//!   and one of them is wrong.
//! * An optional parameter without a default is refused, because "optional" would then mean
//!   "fails at run time".
//! * A `file` parameter with a default is refused, because a default would silently pull a
//!   file the author never chose.
//! * A retry policy with `max_retries: 0` is refused, because it means "never retry" and
//!   that should be written by omitting the policy.
//! * A declared JSON schema that cannot compile is refused, because the run could never
//!   satisfy it.
//!
//! Unknown keys are reported as **warnings**, not errors. A recipe must stay loadable when a
//! newer writer adds a key this build does not understand, but a typo must not silently
//! change behaviour — so it is surfaced, loudly, without blocking the run.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::manifest::{Recipe, RECIPE_DIR_PARAM};
use crate::template;

/// The maximum number of parameters a recipe may declare.
pub const MAX_PARAMETERS: usize = 32;

/// The maximum number of select options a recipe may declare in total.
pub const MAX_TOTAL_SELECT_OPTIONS: usize = 200;

/// The maximum serialized size of the parameters block, in bytes.
pub const MAX_PARAMETERS_SIZE_BYTES: usize = 128 * 1024;

/// The outcome of validating a recipe.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ValidationReport {
    /// The problems that make the recipe unusable.
    pub errors: Vec<String>,
    /// The things that are suspicious but not fatal.
    pub warnings: Vec<String>,
}

impl ValidationReport {
    /// Whether the recipe may be run.
    pub fn is_valid(&self) -> bool {
        self.errors.is_empty()
    }

    /// The error text, one problem per line.
    pub fn error_text(&self) -> String {
        self.errors.join("\n")
    }

    /// The warning text, one problem per line.
    pub fn warning_text(&self) -> String {
        self.warnings.join("\n")
    }

    fn error(&mut self, message: impl Into<String>) {
        self.errors.push(message.into());
    }

    fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }
}

/// Validate a parsed recipe.
pub fn validate_recipe(recipe: &Recipe) -> ValidationReport {
    let mut report = ValidationReport::default();
    validate_prompt_or_instructions(recipe, &mut report);
    validate_retry(recipe, &mut report);
    validate_response_schema(recipe, &mut report);
    validate_parameters(recipe, &mut report);
    validate_template_variables(recipe, &mut report);
    validate_collections(recipe, &mut report);
    report
}

/// Validate a recipe file's raw text, reporting parse failures as errors.
pub fn validate_recipe_text(content: &str) -> ValidationReport {
    let mut report = ValidationReport::default();
    match Recipe::from_content(content) {
        Ok(recipe) => {
            let inner = validate_recipe(&recipe);
            report.errors.extend(inner.errors);
            report.warnings.extend(inner.warnings);
        }
        Err(error) => report.error(error.to_string()),
    }
    report
}

fn validate_prompt_or_instructions(recipe: &Recipe, report: &mut ValidationReport) {
    let has_instructions = recipe
        .instructions
        .as_deref()
        .map(|text| !text.trim().is_empty())
        .unwrap_or(false);
    let has_prompt = recipe
        .prompt
        .as_deref()
        .map(|text| !text.trim().is_empty())
        .unwrap_or(false);
    // A recipe that declares its own steps says what to do in those steps, so it does not
    // also need a top-level prompt. A recipe with no steps does, because otherwise the
    // agent would have nothing to do.
    let has_steps = recipe
        .steps
        .as_ref()
        .map(|steps| !steps.is_empty())
        .unwrap_or(false);
    if !has_instructions && !has_prompt && !has_steps {
        report.error("a recipe must specify at least one of `instructions` or `prompt`");
    }
}

fn validate_retry(recipe: &Recipe, report: &mut ValidationReport) {
    let Some(retry) = &recipe.retry else {
        return;
    };
    if let Err(error) = retry.validate() {
        report.error(format!("invalid retry configuration: {error}"));
    }
    for check in &retry.checks {
        match check {
            crate::manifest::SuccessCheck::Shell { command } => {
                if command.trim().is_empty() {
                    report.error("a retry check's shell command cannot be empty");
                }
            }
            crate::manifest::SuccessCheck::FileExists { path } => {
                if path.trim().is_empty() {
                    report.error("a retry check's file path cannot be empty");
                }
            }
            crate::manifest::SuccessCheck::FileContains { path, text } => {
                if path.trim().is_empty() {
                    report.error("a retry check's file path cannot be empty");
                }
                if text.is_empty() {
                    report.error("a retry check's text cannot be empty");
                }
            }
        }
    }
}

fn validate_response_schema(recipe: &Recipe, report: &mut ValidationReport) {
    let Some(response) = &recipe.response else {
        return;
    };
    let Some(schema) = &response.json_schema else {
        report.error("`response` requires a `json_schema`");
        return;
    };
    if !schema.is_object() {
        report.error("`response.json_schema` must be an object");
        return;
    }
    if schema
        .as_object()
        .map(|map| map.is_empty())
        .unwrap_or(false)
    {
        report.error("`response.json_schema` cannot be empty");
        return;
    }
    if let Err(error) = crate::schema::validate_schema(schema) {
        report.error(format!("`response.json_schema` is invalid: {error}"));
    }
}

fn validate_parameters(recipe: &Recipe, report: &mut ValidationReport) {
    let parameters = recipe.parameter_list();
    if parameters.is_empty() {
        return;
    }
    if parameters.len() > MAX_PARAMETERS {
        report.error(format!(
            "the recipe declares {} parameters but the maximum is {MAX_PARAMETERS}",
            parameters.len()
        ));
        return;
    }
    let total_options: usize = parameters
        .iter()
        .map(|param| {
            param
                .options
                .as_ref()
                .map(|options| options.len())
                .unwrap_or(0)
        })
        .sum();
    if total_options > MAX_TOTAL_SELECT_OPTIONS {
        report.error(format!(
            "the recipe declares {total_options} select options in total but the maximum is {MAX_TOTAL_SELECT_OPTIONS}"
        ));
    }
    if let Ok(serialized) = serde_yaml::to_string(parameters) {
        if serialized.len() > MAX_PARAMETERS_SIZE_BYTES {
            report.error(format!(
                "the serialized parameters exceed the {} KiB limit",
                MAX_PARAMETERS_SIZE_BYTES / 1024
            ));
        }
    }

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut missing_defaults = Vec::new();
    let mut file_with_default = Vec::new();
    let mut select_without_options = Vec::new();
    for parameter in parameters {
        if !seen.insert(parameter.key.as_str()) {
            report.error(format!(
                "duplicate parameter definition: `{}`",
                parameter.key
            ));
        }
        if parameter.key.trim().is_empty() {
            report.error("a parameter's `key` cannot be empty");
        }
        if parameter.key == RECIPE_DIR_PARAM {
            report.error(format!(
                "`{RECIPE_DIR_PARAM}` is reserved and cannot be declared as a parameter"
            ));
        }
        match parameter.requirement {
            crate::manifest::ParameterRequirement::Optional => {
                if parameter.default.is_none() {
                    missing_defaults.push(parameter.key.clone());
                }
            }
            crate::manifest::ParameterRequirement::Required => {
                if parameter.default.is_some() {
                    report.warn(format!(
                        "the required parameter `{}` declares a default, which is never used",
                        parameter.key
                    ));
                }
            }
            crate::manifest::ParameterRequirement::UserPrompt => {}
        }
        if parameter.input_type == crate::manifest::ParameterInputType::File
            && parameter.default.is_some()
        {
            file_with_default.push(parameter.key.clone());
        }
        if parameter.input_type == crate::manifest::ParameterInputType::Select {
            match &parameter.options {
                None => select_without_options.push(parameter.key.clone()),
                Some(options) if options.is_empty() => {
                    select_without_options.push(parameter.key.clone())
                }
                Some(options) => {
                    if !options.contains(&parameter.default.clone().unwrap_or_default())
                        && parameter.default.is_some()
                    {
                        report.error(format!(
                            "the default of the select parameter `{}` is not one of its options",
                            parameter.key
                        ));
                    }
                }
            }
        }
    }
    if !missing_defaults.is_empty() {
        report.error(format!(
            "these optional parameters have no default value: {}",
            missing_defaults.join(", ")
        ));
    }
    if !file_with_default.is_empty() {
        report.error(format!(
            "a file parameter cannot have a default, because it would pull in a file the author never chose: {}",
            file_with_default.join(", ")
        ));
    }
    if !select_without_options.is_empty() {
        report.error(format!(
            "these select parameters declare no options: {}",
            select_without_options.join(", ")
        ));
    }
}

fn validate_template_variables(recipe: &Recipe, report: &mut ValidationReport) {
    let declared: BTreeSet<String> = recipe.parameter_keys().into_iter().collect();
    let mut referenced: BTreeSet<String> = BTreeSet::new();
    for text in [recipe.instructions.as_deref(), recipe.prompt.as_deref()]
        .into_iter()
        .flatten()
    {
        match template::referenced_variables(text) {
            Ok(names) => referenced.extend(names),
            Err(error) => {
                report.error(format!("the template could not be parsed: {error}"));
                return;
            }
        }
    }
    // A parameter may also be used only to hand a value to a child recipe, so the
    // sub-recipes' values count as references too.
    for sub in recipe.sub_recipes.as_deref().unwrap_or(&[]) {
        for value in sub
            .values
            .as_ref()
            .map(|values| values.values())
            .unwrap_or_default()
        {
            match template::referenced_variables(value) {
                Ok(names) => referenced.extend(names),
                Err(error) => {
                    report.error(format!(
                        "the sub-recipe `{}` has a value that could not be parsed: {error}",
                        sub.name
                    ));
                    return;
                }
            }
        }
    }
    // The built-in directory parameter is always available.
    let missing: Vec<&String> = referenced
        .iter()
        .filter(|name| *name != RECIPE_DIR_PARAM && !declared.contains(*name))
        .collect();
    if !missing.is_empty() {
        report.error(format!(
            "the template uses parameters the recipe does not declare: {}",
            missing
                .iter()
                .map(|name| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let unnecessary: Vec<&String> = declared
        .iter()
        .filter(|name| !referenced.contains(*name))
        .collect();
    if !unnecessary.is_empty() {
        report.error(format!(
            "the recipe declares parameters its template never uses: {}",
            unnecessary
                .iter()
                .map(|name| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
}

fn validate_collections(recipe: &Recipe, report: &mut ValidationReport) {
    if let Some(tools) = &recipe.tools {
        for tool in tools {
            if tool.trim().is_empty() {
                report.error("a `tools` entry cannot be empty");
            }
        }
    }
    if let Some(agents) = &recipe.agents {
        for agent in agents {
            if agent.trim().is_empty() {
                report.error("an `agents` entry cannot be empty");
            }
        }
    }
    if let Some(outputs) = &recipe.outputs {
        for output in outputs {
            if output.path.trim().is_empty() {
                report.error("an `outputs` entry needs a `path`");
            }
            if path_escape::is_absolute(&output.path) {
                report.error(format!(
                    "the output path `{}` must be relative to the workspace",
                    output.path
                ));
            }
        }
    }
    if let Some(sub_recipes) = &recipe.sub_recipes {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for sub in sub_recipes {
            if sub.name.trim().is_empty() {
                report.error("a sub-recipe needs a `name`");
            }
            if !seen.insert(sub.name.as_str()) {
                report.error(format!("duplicate sub-recipe name: `{}`", sub.name));
            }
            if sub.path.trim().is_empty() {
                report.error(format!("the sub-recipe `{}` needs a `path`", sub.name));
            }
        }
        // A step that names a child recipe must name one the recipe declares. A typo here
        // would otherwise surface as a missing file at run time, halfway through a workflow.
        if let Some(steps) = &recipe.steps {
            for step in steps {
                let Some(name) = &step.sub_recipe else {
                    continue;
                };
                if !seen.contains(name.as_str()) {
                    report.error(format!(
                        "the step `{}` runs the sub-recipe `{name}`, which the recipe does not declare",
                        step.id
                    ));
                }
            }
        }
    }
    if let Some(extensions) = &recipe.extensions {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for extension in extensions {
            if !seen.insert(extension.name()) {
                report.error(format!("duplicate extension name: `{}`", extension.name()));
            }
        }
    }
}

/// Small helper so the path check reads clearly at the call site.
mod path_escape {
    /// Whether a path is absolute.
    pub fn is_absolute(path: &str) -> bool {
        let path = path.replace('\\', "/");
        path.starts_with('/') || (path.len() > 2 && path.as_bytes()[1] == b':')
    }
}

/// Report the keys a recipe document uses that this build does not understand.
///
/// The check works on the parsed document rather than the [`Recipe`] struct, because a struct
/// has already thrown the unknown keys away.
pub fn unknown_keys(document: &Value) -> Vec<String> {
    const KNOWN: &[&str] = &[
        "version",
        "title",
        "description",
        "instructions",
        "prompt",
        "tools",
        "agents",
        "outputs",
        "extensions",
        "settings",
        "author",
        "parameters",
        "response",
        "sub_recipes",
        "retry",
    ];
    let Some(map) = document.as_object() else {
        return Vec::new();
    };
    let mut unknown: Vec<String> = map
        .keys()
        .filter(|key| !KNOWN.contains(&key.as_str()))
        .cloned()
        .collect();
    unknown.sort();
    unknown
}

#[cfg(test)]
mod tests {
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
    }

    #[test]
    fn a_file_parameter_with_a_default_is_refused() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "prompt: read {{ path }}\nparameters:\n  - key: path\n    input_type: file\n    requirement: optional\n    default: /etc/passwd\n    description: d\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(!report.is_valid());
        assert!(report.error_text().contains("cannot have a default"));
    }

    #[test]
    fn a_duplicate_parameter_is_refused() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "prompt: \"{{ a }} {{ b }}\"\nparameters:\n  - key: a\n    input_type: string\n    requirement: required\n    description: d\n  - key: a\n    input_type: string\n    requirement: required\n    description: d\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.error_text().contains("duplicate parameter"));
    }

    #[test]
    fn an_undeclared_template_variable_is_refused() {
        let recipe = Recipe::from_content(&recipe_yaml("prompt: \"hello {{ missing }}\"\n"))
            .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.error_text().contains("does not declare"));
    }

    #[test]
    fn an_unused_parameter_is_refused() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "prompt: hello\nparameters:\n  - key: unused\n    input_type: string\n    requirement: required\n    description: d\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.error_text().contains("never uses"));
    }

    #[test]
    fn the_reserved_directory_parameter_is_refused() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "prompt: \"hello {{ recipe_dir }}\"\nparameters:\n  - key: recipe_dir\n    input_type: string\n    requirement: required\n    description: d\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.error_text().contains("reserved"));
    }

    #[test]
    fn a_recipe_with_explicit_steps_needs_no_prompt() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "steps:\n  - id: gather\n    prompt: collect the evidence\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.is_valid(), "{}", report.error_text());
    }

    #[test]
    fn a_recipe_with_no_steps_and_no_prompt_is_refused() {
        let recipe = Recipe::from_content("title: T\ndescription: D\n").expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.error_text().contains("`instructions` or `prompt`"));
    }

    #[test]
    fn a_parameter_used_only_by_a_sub_recipe_counts_as_used() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "steps:\n  - id: gather\n    sub_recipe: child\nsub_recipes:\n  - name: child\n    path: ./child.yaml\n    values:\n      topic: \"{{ topic }}\"\nparameters:\n  - key: topic\n    input_type: string\n    requirement: required\n    description: the topic\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.is_valid(), "{}", report.error_text());
    }

    #[test]
    fn a_valid_recipe_passes() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "prompt: \"analyse {{ target }}\"\nparameters:\n  - key: target\n    input_type: string\n    requirement: required\n    description: the target\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.is_valid(), "{}", report.error_text());
    }

    #[test]
    fn a_bad_retry_policy_is_refused() {
        let recipe = Recipe::from_content(&recipe_yaml(
            "prompt: go\nretry:\n  max_retries: 0\n  checks: []\n",
        ))
        .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.error_text().contains("max_retries"));
    }

    #[test]
    fn an_empty_json_schema_is_refused() {
        let recipe =
            Recipe::from_content(&recipe_yaml("prompt: go\nresponse:\n  json_schema: {}\n"))
                .expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.error_text().contains("cannot be empty"));
    }

    #[test]
    fn unknown_keys_are_reported_as_warnings_not_errors() {
        let recipe =
            Recipe::from_content(&recipe_yaml("prompt: go\nfuture_key: 1\n")).expect("parses");
        let report = validate_recipe(&recipe);
        assert!(report.is_valid());
        let document = serde_yaml::from_str::<Value>(&recipe_yaml("prompt: go\nfuture_key: 1\n"))
            .expect("parses");
        assert_eq!(unknown_keys(&document), vec!["future_key".to_string()]);
    }
}
