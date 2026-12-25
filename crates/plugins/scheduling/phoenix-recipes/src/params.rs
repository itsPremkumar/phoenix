use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::manifest::{
    ParameterInputType, ParameterRequirement, Recipe, RecipeParameter, RECIPE_DIR_PARAM,
};
use crate::RecipeError;

pub const MAX_FILE_PARAMETER_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedParameters {
    pub values: BTreeMap<String, Value>,
    pub missing: Vec<String>,
}

impl ResolvedParameters {
    pub fn is_complete(&self) -> bool {
        self.missing.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }
}

pub type UserPromptFn<'a> = &'a dyn Fn(&str, &str) -> Result<String, RecipeError>;

pub fn resolve_parameters(
    recipe: &Recipe,
    supplied: &[(String, String)],
    recipe_dir: Option<&Path>,
    user_prompt: Option<UserPromptFn<'_>>,
) -> Result<ResolvedParameters, RecipeError> {
    let supplied: BTreeMap<&str, &str> = supplied
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let mut values: BTreeMap<String, Value> = BTreeMap::new();
    let mut missing: Vec<String> = Vec::new();

    if let Some(dir) = recipe_dir {
        values.insert(
            RECIPE_DIR_PARAM.to_string(),
            Value::String(dir.display().to_string()),
        );
    }

    for parameter in recipe.parameter_list() {
        let raw = if let Some(value) = supplied.get(parameter.key.as_str()) {
            Some((*value).to_string())
        } else if let Some(default) = &parameter.default {
            Some(default.clone())
        } else if parameter.requirement == ParameterRequirement::UserPrompt {
            match user_prompt {
                Some(prompt) => Some(prompt(&parameter.key, &parameter.description)?),
                None => None,
            }
        } else {
            None
        };

        let Some(raw) = raw else {
            missing.push(parameter.key.clone());
            continue;
        };

        let value = if parameter.input_type == ParameterInputType::File {
            let path = resolve_file_path(&raw, recipe_dir);
            let contents = read_file_parameter(&path)?;
            Value::String(contents)
        } else {
            Value::String(raw)
        };
        values.insert(parameter.key.clone(), value);
    }

    Ok(ResolvedParameters { values, missing })
}

pub fn resolve_parameters_without_file_expansion(
    recipe: &Recipe,
    supplied: &[(String, String)],
    recipe_dir: Option<&Path>,
) -> Result<ResolvedParameters, RecipeError> {
    let mut resolved = resolve_parameters(recipe, supplied, recipe_dir, None)?;
    for parameter in recipe.parameter_list() {
        if parameter.input_type != ParameterInputType::File {
            continue;
        }
        if let Some(value) = resolved.values.get(&parameter.key) {
            if let Some(text) = value.as_str() {
                let path = resolve_file_path(text, recipe_dir);
                resolved.values.insert(
                    parameter.key.clone(),
                    Value::String(path.display().to_string()),
                );
            }
        }
    }
    Ok(resolved)
}

fn resolve_file_path(raw: &str, recipe_dir: Option<&Path>) -> PathBuf {
    let expanded = expand_home(raw);
    let path = Path::new(&expanded);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        match recipe_dir {
            Some(dir) => dir.join(path),
            None => path.to_path_buf(),
        }
    }
}

pub fn expand_home(path: &str) -> String {
    if path == "~" {
        return home_directory()
            .map(|home| home.display().to_string())
            .unwrap_or_else(|| path.to_string());
    }
    if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        if let Some(home) = home_directory() {
            return home.join(rest).display().to_string();
        }
    }
    path.to_string()
}

pub fn home_directory() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

fn read_file_parameter(path: &Path) -> Result<String, RecipeError> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|error| RecipeError::Io(format!("cannot read `{}`: {error}", path.display())))?;
    if metadata.file_type().is_symlink() {
        return Err(RecipeError::Invalid(format!(
            "`{}` is a symbolic link and cannot be used as a file parameter",
            path.display()
        )));
    }
    if !metadata.is_file() {
        return Err(RecipeError::Invalid(format!(
            "`{}` is not a regular file",
            path.display()
        )));
    }
    if metadata.len() as usize > MAX_FILE_PARAMETER_BYTES {
        return Err(RecipeError::Invalid(format!(
            "`{}` is larger than the {} KiB file parameter limit",
            path.display(),
            MAX_FILE_PARAMETER_BYTES / 1024
        )));
    }
    std::fs::read_to_string(path)
        .map_err(|error| RecipeError::Io(format!("cannot read `{}`: {error}", path.display())))
}

pub fn build_recipe(
    content: &str,
    recipe_dir: Option<&Path>,
    supplied: &[(String, String)],
    user_prompt: Option<UserPromptFn<'_>>,
) -> Result<Recipe, RecipeError> {
    let template_recipe = Recipe::from_content(content)?;
    let report = crate::validate::validate_recipe(&template_recipe);
    if !report.is_valid() {
        return Err(RecipeError::Invalid(report.error_text()));
    }
    let resolved = resolve_parameters(&template_recipe, supplied, recipe_dir, user_prompt)?;
    if !resolved.is_complete() {
        return Err(RecipeError::MissingParameters(resolved.missing));
    }
    let rendered = render_recipe(&template_recipe, &resolved.values, recipe_dir)?;
    let report = crate::validate::validate_recipe(&rendered);
    if !report.is_valid() {
        return Err(RecipeError::Invalid(report.error_text()));
    }
    Ok(rendered)
}

pub fn render_recipe(
    recipe: &Recipe,
    values: &BTreeMap<String, Value>,
    recipe_dir: Option<&Path>,
) -> Result<Recipe, RecipeError> {
    let mut rendered = recipe.clone();
    if let Some(instructions) = &recipe.instructions {
        rendered.instructions = Some(crate::template::render(instructions, values, recipe_dir)?);
    }
    if let Some(prompt) = &recipe.prompt {
        rendered.prompt = Some(crate::template::render(prompt, values, recipe_dir)?);
    }
    if let Some(settings) = &recipe.settings {
        let mut settings = settings.clone();
        if let Some(provider) = &settings.provider {
            settings.provider = Some(crate::template::render(provider, values, recipe_dir)?);
        }
        if let Some(model) = &settings.model {
            settings.model = Some(crate::template::render(model, values, recipe_dir)?);
        }
        rendered.settings = Some(settings);
    }
    if let Some(sub_recipes) = &recipe.sub_recipes {
        let mut rendered_subs = Vec::with_capacity(sub_recipes.len());
        for sub in sub_recipes {
            let mut sub = sub.clone();
            sub.path = crate::template::render(&sub.path, values, recipe_dir)?;
            if let Some(sub_values) = &sub.values {
                let mut rendered_values = std::collections::HashMap::new();
                for (key, value) in sub_values {
                    rendered_values.insert(
                        key.clone(),
                        crate::template::render(value, values, recipe_dir)?,
                    );
                }
                sub.values = Some(rendered_values);
            }
            rendered_subs.push(sub);
        }
        rendered.sub_recipes = Some(rendered_subs);
    }
    if let Some(tools) = &recipe.tools {
        let mut rendered_tools = Vec::with_capacity(tools.len());
        for tool in tools {
            rendered_tools.push(crate::template::render(tool, values, recipe_dir)?);
        }
        rendered.tools = Some(rendered_tools);
    }
    if let Some(agents) = &recipe.agents {
        let mut rendered_agents = Vec::with_capacity(agents.len());
        for agent in agents {
            rendered_agents.push(crate::template::render(agent, values, recipe_dir)?);
        }
        rendered.agents = Some(rendered_agents);
    }
    rendered.parameters = None;
    Ok(rendered)
}

pub fn required_parameters(recipe: &Recipe) -> Vec<(String, String)> {
    recipe
        .parameter_list()
        .iter()
        .map(|parameter: &RecipeParameter| (parameter.key.clone(), parameter.description.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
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
    }

    #[test]
    fn a_default_is_used_when_nothing_was_supplied() {
        let recipe = recipe_with(
            "prompt: hi {{ name }}\nparameters:\n  - key: name\n    input_type: string\n    requirement: optional\n    default: anon\n    description: d\n",
        );
        let resolved = resolve_parameters(&recipe, &[], None, None).expect("resolves");
        assert_eq!(resolved.get("name"), Some(&Value::String("anon".into())));
    }

    #[test]
    fn a_missing_required_parameter_is_reported() {
        let recipe = recipe_with(
            "prompt: hi {{ name }}\nparameters:\n  - key: name\n    input_type: string\n    requirement: required\n    description: d\n",
        );
        let resolved = resolve_parameters(&recipe, &[], None, None).expect("resolves");
        assert!(!resolved.is_complete());
        assert_eq!(resolved.missing, vec!["name".to_string()]);
    }

    #[test]
    fn a_user_prompt_parameter_is_asked_for() {
        let recipe = recipe_with(
            "prompt: hi {{ name }}\nparameters:\n  - key: name\n    input_type: string\n    requirement: user_prompt\n    description: your name\n",
        );
        let resolved = resolve_parameters(
            &recipe,
            &[],
            None,
            Some(&|_key: &str, _description: &str| Ok("typed".to_string())),
        )
        .expect("resolves");
        assert_eq!(resolved.get("name"), Some(&Value::String("typed".into())));
    }

    #[test]
    fn a_file_parameter_yields_the_contents() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("input.txt"), "the file body").expect("write");
        let recipe = recipe_with(
            "prompt: read {{ doc }}\nparameters:\n  - key: doc\n    input_type: file\n    requirement: required\n    description: d\n",
        );
        let resolved = resolve_parameters(
            &recipe,
            &[("doc".into(), "input.txt".into())],
            Some(dir.path()),
            None,
        )
        .expect("resolves");
        assert_eq!(
            resolved.get("doc"),
            Some(&Value::String("the file body".into()))
        );
    }

    #[test]
    fn the_recipe_directory_parameter_cannot_be_overridden() {
        let dir = tempfile::tempdir().expect("tempdir");
        let recipe = recipe_with("prompt: hi\n");
        let resolved = resolve_parameters(
            &recipe,
            &[("recipe_dir".into(), "/elsewhere".into())],
            Some(dir.path()),
            None,
        )
        .expect("resolves");
        let value = resolved.get(RECIPE_DIR_PARAM).expect("present");
        assert!(
            value.as_str().unwrap().contains("recipe_dir") || !value.as_str().unwrap().is_empty()
        );
        assert_ne!(value, &Value::String("/elsewhere".into()));
    }

    #[test]
    fn building_a_recipe_renders_the_placeholders_away() {
        let content = "title: T\ndescription: D\nprompt: hello {{ name }}\nparameters:\n  - key: name\n    input_type: string\n    requirement: required\n    description: d\n";
        let recipe =
            build_recipe(content, None, &[("name".into(), "bob".into())], None).expect("builds");
        assert_eq!(recipe.prompt.as_deref(), Some("hello bob"));
        assert!(recipe.parameters.is_none());
    }

    #[test]
    fn building_a_recipe_with_a_missing_parameter_is_refused() {
        let content = "title: T\ndescription: D\nprompt: hello {{ name }}\nparameters:\n  - key: name\n    input_type: string\n    requirement: required\n    description: d\n";
        let error = build_recipe(content, None, &[], None).expect_err("refused");
        assert!(matches!(error, RecipeError::MissingParameters(_)));
    }
}
