//! The recipe manifest: the on-disk schema of a Phoenix recipe.
//!
//! A *recipe* is a declarative, parameterized description of a repeatable agent job. It is the
//! **source** a workflow plan is generated from, not the plan itself: Phoenix's workflow engine
//! (`phoenix-storage`'s plan graphs) executes a graph, and a recipe is the portable, versioned,
//! human-editable description of how to build and run one.
//!
//! The schema is deliberately close to the reference implementation's recipe format so that a
//! recipe written for it loads here unchanged, with two deliberate differences:
//!
//! * `provider`/`model` are the canonical names; `goose_provider`/`goose_model` are accepted as
//!   aliases so an existing recipe keeps working.
//! * A handful of Phoenix-only keys (`tools`, `agents`, `outputs`) narrow or extend what the
//!   recipe may do. They are additive: a recipe that omits them behaves exactly as the
//!   reference does.
//!
//! Unknown keys are *not* an error — a recipe must stay loadable when a newer writer adds a key
//! this build does not understand — but [`crate::validate::validate_recipe`] reports them as
//! warnings so a typo never changes behaviour silently.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The file extensions a recipe may use.
pub const RECIPE_FILE_EXTENSIONS: &[&str] = &["yaml", "yml", "json"];

/// The built-in parameter that always resolves to the recipe's own directory.
pub const RECIPE_DIR_PARAM: &str = "recipe_dir";

fn default_version() -> String {
    "1.0.0".to_string()
}

/// A recipe: a titled, described, optionally parameterized agent job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    /// The recipe file format version. Defaults to `1.0.0`.
    #[serde(default = "default_version")]
    pub version: String,
    /// Human-readable title. Required.
    pub title: String,
    /// What this recipe does. Required.
    pub description: String,
    /// The full task description handed to the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// A short kickoff prompt. At least one of `instructions`/`prompt` is required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The tools the recipe is allowed to use. Empty means "inherit the caller's tools".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    /// The named bot profiles the recipe may delegate to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<String>>,
    /// Files the recipe asks the agent to write when it completes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Vec<RecipeOutput>>,
    /// The explicit steps of the workflow.
    ///
    /// A recipe may declare its steps outright, or leave them out and let the planner split
    /// the instructions on `## Step ...` headings. Declaring them is better: the graph is then
    /// reviewable before anything runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<RecipeStep>>,
    /// The extensions (MCP servers) the recipe needs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<RecipeExtension>>,
    /// Model and turn settings for this recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<RecipeSettings>,
    /// Who wrote the recipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<RecipeAuthor>,
    /// The parameters the recipe accepts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Vec<RecipeParameter>>,
    /// The structured response the recipe must produce.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<RecipeResponse>,
    /// Child recipes this recipe composes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_recipes: Option<Vec<SubRecipe>>,
    /// The retry policy, including post-run success checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<RetryConfig>,
}

/// One step of a recipe's workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeStep {
    /// The step's identifier, unique within the recipe.
    pub id: String,
    /// A short title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What the step does. Defaults to the step's `id` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// The steps that must finish first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Vec<String>>,
    /// The specialist role the step runs under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The observable criteria that decide whether the step is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// The child recipe this step runs, by name.
    ///
    /// A step that names a child recipe runs *that recipe* rather than a prompt: the
    /// child's plan executes in its own session, and the child's output is the step's
    /// output. The name must be one of the recipe's `sub_recipes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_recipe: Option<String>,
    /// The step's priority, from -100 to 100.
    #[serde(default)]
    pub priority: Option<i64>,
}

/// A file the recipe wants written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeOutput {
    /// Workspace-relative path.
    pub path: String,
    /// What the file holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// Who wrote the recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeAuthor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<String>,
}

/// Model and turn settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeSettings {
    /// The provider to route to. `goose_provider` is accepted as an alias.
    #[serde(
        default,
        alias = "goose_provider",
        skip_serializing_if = "Option::is_none"
    )]
    pub provider: Option<String>,
    /// The model to use. `goose_model` is accepted as an alias.
    #[serde(
        default,
        alias = "goose_model",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// The turn ceiling for the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<usize>,
}

/// The structured response a recipe must produce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeResponse {
    /// A JSON Schema the final output must satisfy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<Value>,
}

/// A child recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubRecipe {
    /// The name the agent refers to it by.
    pub name: String,
    /// The path to the child recipe, relative to the parent's directory.
    pub path: String,
    /// Fixed values for the child's parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<std::collections::HashMap<String, String>>,
    /// Whether repeating this child must run sequentially rather than in parallel.
    #[serde(default)]
    pub sequential_when_repeated: bool,
    /// A short description shown to the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// How a parameter must be supplied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterRequirement {
    /// Must be supplied; the recipe cannot run without it.
    Required,
    /// May be supplied; a default must be declared.
    Optional,
    /// Asked for interactively when the value was not supplied.
    UserPrompt,
}

/// The kind of value a parameter accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterInputType {
    String,
    Number,
    Boolean,
    Date,
    /// A path to a file. The file's *contents* replace the value.
    File,
    /// One of a fixed set of options.
    Select,
}

impl ParameterInputType {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            ParameterInputType::String => "string",
            ParameterInputType::Number => "number",
            ParameterInputType::Boolean => "boolean",
            ParameterInputType::Date => "date",
            ParameterInputType::File => "file",
            ParameterInputType::Select => "select",
        }
    }
}

impl ParameterRequirement {
    /// The stable wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            ParameterRequirement::Required => "required",
            ParameterRequirement::Optional => "optional",
            ParameterRequirement::UserPrompt => "user_prompt",
        }
    }
}

/// One declared parameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeParameter {
    /// The name used in `{{ name }}` templates.
    pub key: String,
    /// The kind of value accepted.
    pub input_type: ParameterInputType,
    /// How the value must be supplied.
    pub requirement: ParameterRequirement,
    /// What the parameter is for.
    pub description: String,
    /// The default value. Always a string.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// The allowed values, for a `select` parameter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
}

/// The retry policy for a recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetryConfig {
    /// How many times a failed attempt may be retried. Must be greater than zero.
    pub max_retries: u32,
    /// The checks that decide whether an attempt succeeded.
    #[serde(default)]
    pub checks: Vec<SuccessCheck>,
    /// A command run after a failed attempt, to reset state before the retry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_failure: Option<String>,
    /// The budget for one success check, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    /// The budget for the `on_failure` command, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_failure_timeout_seconds: Option<u64>,
}

impl RetryConfig {
    /// The default budget for one success check.
    pub const DEFAULT_TIMEOUT_SECONDS: u64 = 300;
    /// The default budget for the `on_failure` command.
    pub const DEFAULT_ON_FAILURE_TIMEOUT_SECONDS: u64 = 600;

    /// Check the policy's own invariants.
    pub fn validate(&self) -> Result<(), String> {
        if self.max_retries == 0 {
            return Err("max_retries must be greater than 0".into());
        }
        if let Some(timeout) = self.timeout_seconds {
            if timeout == 0 {
                return Err("timeout_seconds must be greater than 0 if specified".into());
            }
        }
        if let Some(timeout) = self.on_failure_timeout_seconds {
            if timeout == 0 {
                return Err(
                    "on_failure_timeout_seconds must be greater than 0 if specified".into(),
                );
            }
        }
        Ok(())
    }

    /// The effective success-check budget.
    pub fn effective_timeout(&self) -> u64 {
        self.timeout_seconds
            .unwrap_or(Self::DEFAULT_TIMEOUT_SECONDS)
    }

    /// The effective `on_failure` budget.
    pub fn effective_on_failure_timeout(&self) -> u64 {
        self.on_failure_timeout_seconds
            .unwrap_or(Self::DEFAULT_ON_FAILURE_TIMEOUT_SECONDS)
    }
}

/// A post-run check that decides whether an attempt succeeded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SuccessCheck {
    /// Run a shell command; a non-zero exit status means the attempt failed.
    #[serde(alias = "shell")]
    Shell { command: String },
    /// A file exists inside the workspace.
    ///
    /// This check needs no shell, so it works in a workspace where shell execution is
    /// disabled — which is the usual case, and the case where "did the agent write the
    /// report?" is the only thing a recipe needs to know.
    FileExists { path: String },
    /// A file inside the workspace contains a piece of text.
    FileContains { path: String, text: String },
}

/// An extension (an MCP server) a recipe needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RecipeExtension {
    /// A server started over stdio.
    Stdio {
        name: String,
        #[serde(default)]
        description: String,
        cmd: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default, alias = "env")]
        envs: std::collections::HashMap<String, String>,
        #[serde(default)]
        env_keys: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundled: Option<bool>,
        #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
        available_tools: std::collections::HashMap<String, String>,
    },
    /// A server reached over streamable HTTP.
    #[serde(rename = "streamable_http")]
    StreamableHttp {
        name: String,
        #[serde(default)]
        description: String,
        uri: String,
        #[serde(default)]
        envs: std::collections::HashMap<String, String>,
        #[serde(default)]
        env_keys: Vec<String>,
        #[serde(default)]
        headers: std::collections::HashMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundled: Option<bool>,
    },
    /// A built-in extension shipped with the runtime.
    Builtin {
        name: String,
        #[serde(default)]
        description: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout: Option<u64>,
    },
}

impl RecipeExtension {
    /// The extension's name.
    pub fn name(&self) -> &str {
        match self {
            RecipeExtension::Stdio { name, .. }
            | RecipeExtension::StreamableHttp { name, .. }
            | RecipeExtension::Builtin { name, .. } => name,
        }
    }
}

impl Recipe {
    /// Parse a recipe from YAML or JSON text.
    ///
    /// A document with a top-level `recipe:` key is unwrapped first, so a recipe that was
    /// exported from a desktop-style wrapper still loads.
    pub fn from_content(content: &str) -> Result<Self, crate::RecipeError> {
        // A file written by a Windows editor may start with a byte-order mark. The mark is
        // not part of the document, and a YAML parser reads it as a second document.
        let content = content.strip_prefix('\u{feff}').unwrap_or(content);
        let document = match serde_yaml::from_str::<serde_yaml::Value>(content) {
            Ok(value) => serde_yaml::to_value(&value)
                .map_err(|error| crate::RecipeError::Parse(error.to_string()))?,
            // Fall back to JSON, which serde_yaml's mapping rules do not always accept.
            Err(yaml_error) => match serde_json::from_str::<Value>(content) {
                Ok(json) => serde_yaml::to_value(json)
                    .map_err(|error| crate::RecipeError::Parse(error.to_string()))?,
                Err(_) => {
                    return Err(crate::RecipeError::Parse(parse_hint(
                        content,
                        &strip_error_location(&yaml_error.to_string()),
                    )))
                }
            },
        };
        let inner = document.get("recipe").cloned().unwrap_or(document);
        let recipe: Recipe = serde_yaml::from_value(inner).map_err(|error| {
            crate::RecipeError::Parse(parse_hint(
                content,
                &strip_error_location(&error.to_string()),
            ))
        })?;
        Ok(recipe)
    }

    /// Serialize the recipe back to YAML.
    pub fn to_yaml(&self) -> Result<String, crate::RecipeError> {
        serde_yaml::to_string(self).map_err(|error| crate::RecipeError::Parse(error.to_string()))
    }

    /// The text handed to the agent: `instructions` and `prompt` joined.
    pub fn effective_prompt(&self) -> Option<String> {
        let instructions = self
            .instructions
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let prompt = self
            .prompt
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        match (instructions, prompt) {
            (Some(instructions), Some(prompt)) => Some(format!("{instructions}\n\n{prompt}")),
            (Some(instructions), None) => Some(instructions.to_string()),
            (None, Some(prompt)) => Some(prompt.to_string()),
            (None, None) => None,
        }
    }

    /// The parameters, or an empty slice.
    pub fn parameter_list(&self) -> &[RecipeParameter] {
        self.parameters.as_deref().unwrap_or(&[])
    }

    /// Look up a declared parameter by key.
    pub fn parameter(&self, key: &str) -> Option<&RecipeParameter> {
        self.parameter_list().iter().find(|param| param.key == key)
    }

    /// The declared parameter keys.
    pub fn parameter_keys(&self) -> Vec<String> {
        self.parameter_list()
            .iter()
            .map(|param| param.key.clone())
            .collect()
    }

    /// The provider this recipe asks for, if any.
    pub fn provider(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.provider.as_deref())
    }

    /// The model this recipe asks for, if any.
    pub fn model(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.model.as_deref())
    }
}

/// Remove the `at line N column M` suffix a serde error carries.
///
/// The suffix points into the *rendered* value, which for a template is not where the operator
/// is looking, so it is noise rather than help.
pub fn strip_error_location(message: &str) -> String {
    message
        .split(" at line")
        .next()
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Add a hint to a YAML error.
///
/// The commonest mistake in a recipe is leaving a template placeholder unquoted. YAML
/// reads a value that *starts* with `{{` as the start of a flow mapping, and the resulting
/// message points at a column rather than at the mistake.
fn parse_hint(content: &str, message: &str) -> String {
    if content.contains("{{") {
        return format!(
            "{message}\nA template placeholder like `{{{{ name }}}}` must be quoted: \
             write `prompt: \"do {{{{ name }}}}\"` rather than `prompt: {{{{ name }}}}`."
        );
    }
    message.to_string()
}

#[cfg(test)]
mod tests {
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
    }

    #[test]
    fn effective_prompt_joins_instructions_and_prompt() {
        let recipe =
            Recipe::from_content("title: T\ndescription: D\ninstructions: Do this\nprompt: Now\n")
                .expect("parses");
        let prompt = recipe.effective_prompt().expect("a prompt");
        assert_eq!(prompt, "Do this\n\nNow");
    }

    #[test]
    fn retry_validation_rejects_zero_max_retries() {
        let retry = RetryConfig {
            max_retries: 0,
            checks: Vec::new(),
            on_failure: None,
            timeout_seconds: None,
            on_failure_timeout_seconds: None,
        };
        assert!(retry.validate().is_err());
    }

    #[test]
    fn error_locations_are_stripped() {
        assert_eq!(
            strip_error_location("title: missing field `title` at line 3 column 1"),
            "title: missing field `title`"
        );
    }

    #[test]
    fn an_unquoted_placeholder_gets_a_hint() {
        // A value that *starts* with `{{` is read by YAML as the start of a flow mapping.
        let error = Recipe::from_content("title: T\ndescription: D\nprompt: {{ name }}\n")
            .expect_err("refused");
        assert!(
            error.to_string().contains("must be quoted"),
            "{}",
            error
        );
    }

    #[test]
    fn a_quoted_placeholder_parses() {
        let recipe =
            Recipe::from_content("title: T\ndescription: D\nprompt: \"do {{ name }}\"\n")
                .expect("parses");
        assert_eq!(recipe.prompt.as_deref(), Some("do {{ name }}"));
    }
}
