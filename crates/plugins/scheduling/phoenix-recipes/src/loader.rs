use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::manifest::{Recipe, RECIPE_FILE_EXTENSIONS};
use crate::RecipeError;

pub const RECIPE_PATH_ENV_VAR: &str = "PHOENIX_RECIPE_PATH";

pub const MAX_RECIPE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeFile {
    pub content: String,
    pub parent_dir: PathBuf,
    pub file_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeSummary {
    pub id: String,
    pub name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub parameters: Vec<String>,
    pub path: PathBuf,
    pub valid: bool,
    pub error: Option<String>,
}

pub fn short_id_from_path(path: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn search_directories() -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = Vec::new();
    let mut push = |candidate: PathBuf| {
        if candidate.is_dir() && !directories.contains(&candidate) {
            directories.push(candidate);
        }
    };

    push(PathBuf::from("."));

    if let Some(raw) = std::env::var_os(RECIPE_PATH_ENV_VAR) {
        let raw = raw.to_string_lossy().to_string();
        let separator = if cfg!(windows) { ';' } else { ':' };
        for entry in raw.split(separator) {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            push(PathBuf::from(entry));
        }
    }

    if let Some(config) = config_directory() {
        push(config.join("recipes"));
    }

    if let Ok(cwd) = std::env::current_dir() {
        push(cwd.join(".phoenix").join("recipes"));
        push(cwd.join(".agents").join("recipes"));
    }

    if let Some(home) = crate::params::home_directory() {
        push(home.join(".agents").join("recipes"));
    }

    directories
}

pub fn config_directory() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("PHOENIX_HOME") {
        if !explicit.trim().is_empty() {
            return Some(PathBuf::from(explicit));
        }
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|base| PathBuf::from(base).join("phoenix"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| crate::params::home_directory().map(|home| home.join(".config")))
            .map(|base| base.join("phoenix"))
    }
}

pub fn read_recipe_file(path: impl AsRef<Path>) -> Result<RecipeFile, RecipeError> {
    let raw = path.as_ref().to_string_lossy().to_string();
    let expanded = crate::params::expand_home(&raw);
    let path = PathBuf::from(expanded);
    let metadata = std::fs::symlink_metadata(&path)
        .map_err(|error| RecipeError::Io(format!("cannot read `{}`: {error}", path.display())))?;
    if metadata.file_type().is_symlink() {
        return Err(RecipeError::Invalid(format!(
            "`{}` is a symbolic link and cannot be used as a recipe",
            path.display()
        )));
    }
    if !metadata.is_file() {
        return Err(RecipeError::Invalid(format!(
            "`{}` is not a regular file",
            path.display()
        )));
    }
    if metadata.len() > MAX_RECIPE_BYTES {
        return Err(RecipeError::Invalid(format!(
            "`{}` is larger than the {MAX_RECIPE_BYTES} byte recipe limit",
            path.display()
        )));
    }
    let content = std::fs::read_to_string(&path)
        .map_err(|error| RecipeError::Io(format!("cannot read `{}`: {error}", path.display())))?;
    let parent_dir = path
        .parent()
        .map(|parent| {
            parent
                .canonicalize()
                .unwrap_or_else(|_| parent.to_path_buf())
        })
        .ok_or_else(|| {
            RecipeError::Invalid(format!("`{}` has no parent directory", path.display()))
        })?;
    Ok(RecipeFile {
        content,
        parent_dir,
        file_path: path,
    })
}

pub fn find_recipe_file(name: &str) -> Result<PathBuf, RecipeError> {
    let directories = search_directories();
    if name.chars().any(|ch| ch == '/' || ch == '\\')
        || name.starts_with('.')
        || name.starts_with('~')
    {
        let path = PathBuf::from(crate::params::expand_home(name));
        if path.is_file() {
            return Ok(path);
        }
        return Err(RecipeError::NotFound(format!(
            "the recipe file `{}` does not exist",
            path.display()
        )));
    }
    for directory in &directories {
        for extension in RECIPE_FILE_EXTENSIONS {
            let candidate = directory.join(format!("{name}.{extension}"));
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    let searched = directories
        .iter()
        .map(|dir| dir.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    Err(RecipeError::NotFound(format!(
        "no recipe named `{name}` was found in: {searched}"
    )))
}

pub fn list_recipes() -> Vec<RecipeSummary> {
    let mut summaries = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for directory in search_directories() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
                continue;
            };
            if !RECIPE_FILE_EXTENSIONS
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(extension))
            {
                continue;
            }
            let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
            if seen.contains(&canonical) {
                continue;
            }
            seen.push(canonical);
            summaries.push(summarize(&path));
        }
    }
    summaries
}

pub fn summarize(path: &Path) -> RecipeSummary {
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut summary = RecipeSummary {
        id: short_id_from_path(path),
        name,
        title: None,
        description: None,
        parameters: Vec::new(),
        path: path.to_path_buf(),
        valid: false,
        error: None,
    };
    match read_recipe_file(path) {
        Ok(file) => match Recipe::from_content(&file.content) {
            Ok(recipe) => {
                summary.title = Some(recipe.title.clone());
                summary.description = Some(recipe.description.clone());
                summary.parameters = recipe.parameter_keys();
                let report = crate::validate::validate_recipe(&recipe);
                summary.valid = report.is_valid();
                if !report.is_valid() {
                    summary.error = Some(report.error_text());
                }
            }
            Err(error) => summary.error = Some(error.to_string()),
        },
        Err(error) => summary.error = Some(error.to_string()),
    }
    summary
}

pub trait RecipeStoreBackend: Send + Sync {
    fn save(&self, slug: &str, yaml: &str) -> Result<(), RecipeError>;
}

static RECIPE_BACKEND: std::sync::OnceLock<std::sync::Arc<dyn RecipeStoreBackend>> =
    std::sync::OnceLock::new();
static MEMORY_RECIPES: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<PathBuf, String>>,
> = std::sync::OnceLock::new();

pub fn set_recipe_store_backend(backend: std::sync::Arc<dyn RecipeStoreBackend>) {
    let _ = RECIPE_BACKEND.set(backend);
}

pub fn save_recipe(recipe: &Recipe, directory: &Path) -> Result<PathBuf, RecipeError> {
    let stem = slugify(&recipe.title);
    let content = recipe.to_yaml()?;
    if let Some(backend) = RECIPE_BACKEND.get() {
        backend.save(&stem, &content)?;
        return Ok(directory.join(format!("{stem}.yaml")));
    }
    let store =
        MEMORY_RECIPES.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let mut guard = store
        .lock()
        .map_err(|e| RecipeError::Io(format!("recipe store lock poisoned: {e}")))?;
    let mut candidate = directory.join(format!("{stem}.yaml"));
    let mut suffix = 1;
    while guard.contains_key(&candidate) {
        candidate = directory.join(format!("{stem}-{suffix}.yaml"));
        suffix += 1;
        if suffix > 1000 {
            return Err(RecipeError::Invalid(
                "too many recipes with the same title in this directory".into(),
            ));
        }
    }
    guard.insert(candidate.clone(), content);
    Ok(candidate)
}

pub fn slugify(title: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.push(ch.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "untitled-recipe".to_string()
    } else {
        slug
    }
}

pub fn load_recipe(
    name: &str,
    supplied: &[(String, String)],
    user_prompt: Option<&dyn Fn(&str, &str) -> Result<String, RecipeError>>,
) -> Result<Recipe, RecipeError> {
    let path = find_recipe_file(name)?;
    let file = read_recipe_file(&path)?;
    crate::params::build_recipe(&file.content, Some(&file.parent_dir), supplied, user_prompt)
}

pub fn load_recipe_verbatim(name: &str) -> Result<(Recipe, RecipeFile), RecipeError> {
    let path = find_recipe_file(name)?;
    let file = read_recipe_file(&path)?;
    let recipe = Recipe::from_content(&file.content)?;
    Ok((recipe, file))
}

pub fn load_recipe_plan(
    name: &str,
    supplied: &[(String, String)],
) -> Result<crate::plan::RecipePlan, RecipeError> {
    let path = find_recipe_file(name)?;
    let file = read_recipe_file(&path)?;
    let recipe =
        crate::params::build_recipe(&file.content, Some(&file.parent_dir), supplied, None)?;
    crate::plan::RecipePlan::from_recipe_in(&recipe, Some(file.parent_dir))
}

pub fn load_sub_recipe(
    parent_dir: &std::path::Path,
    path: &str,
    values: &[(String, String)],
) -> Result<crate::plan::RecipePlan, RecipeError> {
    let candidate = std::path::Path::new(path);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        parent_dir.join(candidate)
    };
    let file = read_recipe_file(&resolved)?;
    let recipe = crate::params::build_recipe(&file.content, Some(&file.parent_dir), values, None)?;
    crate::plan::RecipePlan::from_recipe_in(&recipe, Some(file.parent_dir))
}

pub fn parameter_defaults(recipe: &Recipe) -> BTreeMap<String, String> {
    recipe
        .parameter_list()
        .iter()
        .filter_map(|parameter| {
            parameter
                .default
                .clone()
                .map(|default| (parameter.key.clone(), default))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_becomes_a_slug() {
        assert_eq!(slugify("Code Review Assistant"), "code-review-assistant");
        assert_eq!(slugify("  "), "untitled-recipe");
        assert_eq!(slugify("A/B: C"), "a-b-c");
    }

    #[test]
    fn an_identifier_is_stable_for_a_path() {
        let first = short_id_from_path(Path::new("/tmp/a.yaml"));
        let second = short_id_from_path(Path::new("/tmp/a.yaml"));
        assert_eq!(first, second);
        assert_ne!(first, short_id_from_path(Path::new("/tmp/b.yaml")));
    }

    #[test]
    fn a_saved_recipe_can_be_read_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let recipe =
            Recipe::from_content("title: My Recipe\ndescription: D\nprompt: P\n").expect("parses");
        let path = save_recipe(&recipe, dir.path()).expect("saves");
        assert!(path.exists());
        let file = read_recipe_file(&path).expect("reads");
        let round_tripped = Recipe::from_content(&file.content).expect("parses");
        assert_eq!(round_tripped.title, "My Recipe");
    }

    #[test]
    fn saving_twice_does_not_overwrite() {
        let dir = tempfile::tempdir().expect("tempdir");
        let recipe =
            Recipe::from_content("title: Same\ndescription: D\nprompt: P\n").expect("parses");
        let first = save_recipe(&recipe, dir.path()).expect("saves");
        let second = save_recipe(&recipe, dir.path()).expect("saves");
        assert_ne!(first, second);
    }

    #[test]
    fn a_symbolic_link_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("real.yaml");
        std::fs::write(&target, "title: T\ndescription: D\nprompt: P\n").expect("write");
        let link = dir.path().join("link.yaml");
        #[cfg(windows)]
        {
            if std::os::windows::fs::symlink_file(&target, &link).is_err() {
                return;
            }
        }
        #[cfg(not(windows))]
        std::os::unix::fs::symlink(&target, &link).expect("link");
        let error = read_recipe_file(&link).expect_err("refused");
        assert!(error.to_string().contains("symbolic link"));
    }
}
