use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const RECIPE_FILE_EXTENSIONS: &[&str] = &["yaml", "yml", "json"];

pub const RECIPE_DIR_PARAM: &str = "recipe_dir";

fn default_version() -> String {
    "1.0.0".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    #[serde(default = "default_version")]
    pub version: String,
    pub title: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outputs: Option<Vec<RecipeOutput>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<RecipeStep>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<RecipeExtension>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<RecipeSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<RecipeAuthor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Vec<RecipeParameter>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<RecipeResponse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_recipes: Option<Vec<SubRecipe>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<RetryConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeStep {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_recipe: Option<String>,
    #[serde(default)]
    pub priority: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeOutput {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeAuthor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeSettings {
    #[serde(
        default,
        alias = "goose_provider",
        skip_serializing_if = "Option::is_none"
    )]
    pub provider: Option<String>,
    #[serde(
        default,
        alias = "phoenix_model",
        alias = "goose_model",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_schema: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SubRecipe {
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<std::collections::HashMap<String, String>>,
    #[serde(default)]
    pub sequential_when_repeated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterRequirement {
    Required,
    Optional,
    UserPrompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterInputType {
    String,
    Number,
    Boolean,
    Date,
    File,
    Select,
}

impl ParameterInputType {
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
    pub fn as_str(&self) -> &'static str {
        match self {
            ParameterRequirement::Required => "required",
            ParameterRequirement::Optional => "optional",
            ParameterRequirement::UserPrompt => "user_prompt",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeParameter {
    pub key: String,
    pub input_type: ParameterInputType,
    pub requirement: ParameterRequirement,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetryConfig {
    pub max_retries: u32,
    #[serde(default)]
    pub checks: Vec<SuccessCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_failure: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_failure_timeout_seconds: Option<u64>,
}

impl RetryConfig {
    pub const DEFAULT_TIMEOUT_SECONDS: u64 = 300;
    pub const DEFAULT_ON_FAILURE_TIMEOUT_SECONDS: u64 = 600;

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

    pub fn effective_timeout(&self) -> u64 {
        self.timeout_seconds
            .unwrap_or(Self::DEFAULT_TIMEOUT_SECONDS)
    }

    pub fn effective_on_failure_timeout(&self) -> u64 {
        self.on_failure_timeout_seconds
            .unwrap_or(Self::DEFAULT_ON_FAILURE_TIMEOUT_SECONDS)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SuccessCheck {
    #[serde(alias = "shell")]
    Shell { command: String },
    FileExists { path: String },
    FileContains { path: String, text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RecipeExtension {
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
    pub fn name(&self) -> &str {
        match self {
            RecipeExtension::Stdio { name, .. }
            | RecipeExtension::StreamableHttp { name, .. }
            | RecipeExtension::Builtin { name, .. } => name,
        }
    }
}

impl Recipe {
    pub fn from_content(content: &str) -> Result<Self, crate::RecipeError> {
        let content = content.strip_prefix('\u{feff}').unwrap_or(content);
        let document = match serde_yaml::from_str::<serde_yaml::Value>(content) {
            Ok(value) => serde_yaml::to_value(&value)
                .map_err(|error| crate::RecipeError::Parse(error.to_string()))?,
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

    pub fn to_yaml(&self) -> Result<String, crate::RecipeError> {
        serde_yaml::to_string(self).map_err(|error| crate::RecipeError::Parse(error.to_string()))
    }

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

    pub fn parameter_list(&self) -> &[RecipeParameter] {
        self.parameters.as_deref().unwrap_or(&[])
    }

    pub fn parameter(&self, key: &str) -> Option<&RecipeParameter> {
        self.parameter_list().iter().find(|param| param.key == key)
    }

    pub fn parameter_keys(&self) -> Vec<String> {
        self.parameter_list()
            .iter()
            .map(|param| param.key.clone())
            .collect()
    }

    pub fn provider(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.provider.as_deref())
    }

    pub fn model(&self) -> Option<&str> {
        self.settings
            .as_ref()
            .and_then(|settings| settings.model.as_deref())
    }
}

pub fn strip_error_location(message: &str) -> String {
    message
        .split(" at line")
        .next()
        .unwrap_or_default()
        .trim()
        .to_string()
}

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
    fn the_phoenix_model_alias_is_accepted() {
        let recipe = Recipe::from_content(
            r#"
title: T
description: D
prompt: P
settings:
  phoenix_model: claude-sonnet-4
"#,
        )
        .expect("parses");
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
        let error = Recipe::from_content("title: T\ndescription: D\nprompt: {{ name }}\n")
            .expect_err("refused");
        assert!(error.to_string().contains("must be quoted"), "{}", error);
    }

    #[test]
    fn a_quoted_placeholder_parses() {
        let recipe = Recipe::from_content("title: T\ndescription: D\nprompt: \"do {{ name }}\"\n")
            .expect("parses");
        assert_eq!(recipe.prompt.as_deref(), Some("do {{ name }}"));
    }
}
