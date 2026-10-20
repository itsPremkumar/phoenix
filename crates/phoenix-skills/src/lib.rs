//! SKILL.md discovery and loading (Codex-style skills).
//!
//! A skill is a directory containing a `SKILL.md` file with YAML-ish front matter
//! (`name`, `description`) followed by the skill instructions. Phoenix scans user
//! and project skill directories, builds a bounded index that is injected into the
//! system prompt, and exposes a `skill` tool that loads one skill's full text.

use std::fs;
use std::path::{Path, PathBuf};

mod library;
pub use library::{LibraryError, ManagedSkill, PendingSkillChange, SkillLibrary};

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// Alternate names the skill can be addressed by.
    pub aliases: Vec<String>,
    pub path: PathBuf,
    pub body: String,
    pub source: SkillSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillSource {
    User,
    Project,
}

#[derive(Debug, Error)]
pub enum SkillError {
    #[error("skill `{0}` not found")]
    NotFound(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid skill manifest: {0}")]
    Invalid(String),
}

fn unquote(value: &str) -> String {
    value
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

/// Discover skills in the given directories. Each directory may contain either
/// skill directories (`<dir>/<name>/SKILL.md`) or a flat list of `SKILL.md`
/// files; both shapes are accepted. Later directories take precedence on name
/// collisions (project over user).
pub fn discover_skills(dirs: &[PathBuf]) -> Vec<Skill> {
    let mut skills: Vec<Skill> = Vec::new();
    for (index, dir) in dirs.iter().enumerate() {
        let source = if index == 0 {
            SkillSource::User
        } else {
            SkillSource::Project
        };
        walk_dir(dir, source, &mut skills);
    }
    // De-duplicate by name, keeping the last (highest precedence) entry.
    let mut seen = std::collections::BTreeSet::new();
    let mut deduped: Vec<Skill> = Vec::new();
    for skill in skills.into_iter().rev() {
        if seen.insert(skill.name.clone()) {
            deduped.push(skill);
        }
    }
    deduped.reverse();
    deduped
}

fn walk_dir(dir: &Path, source: SkillSource, out: &mut Vec<Skill>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        if entry
            .file_type()
            .map(|kind| kind.is_symlink())
            .unwrap_or(true)
        {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            // Archive/state directories are metadata, not active skill directories. Hidden
            // subtrees are not traversed so recoverable archives can live beside skills safely.
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with('.'))
            {
                continue;
            }
            let candidate = path.join("SKILL.md");
            if candidate.is_file() {
                if let Ok(skill) = parse_skill(&candidate, source) {
                    out.push(skill);
                }
            } else {
                walk_dir(&path, source, out);
            }
        } else if path.file_name().and_then(|name| name.to_str()) == Some("SKILL.md") {
            if let Ok(skill) = parse_skill(&path, source) {
                out.push(skill);
            }
        }
    }
}

fn parse_skill(path: &Path, source: SkillSource) -> Result<Skill, SkillError> {
    let contents = fs::read_to_string(path)?;
    let (front, body) = split_front_matter(&contents);
    let mut name = None;
    let mut description = None;
    let mut aliases: Vec<String> = Vec::new();
    for line in front.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("name:") {
            name = Some(unquote(value.trim()));
        } else if let Some(value) = line.strip_prefix("description:") {
            description = Some(unquote(value.trim()));
        } else if let Some(value) = line.strip_prefix("aliases:") {
            // A comma or whitespace separated list, optionally bracketed.
            aliases = value
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .split([',', ' ', '\t'])
                .map(unquote)
                .filter(|alias| !alias.is_empty())
                .collect();
        }
    }
    let name = name.ok_or_else(|| SkillError::Invalid(format!("{path:?}: missing `name`")))?;
    let description = description
        .ok_or_else(|| SkillError::Invalid(format!("{path:?}: missing `description`")))?;
    if name.trim().is_empty() || description.trim().is_empty() {
        return Err(SkillError::Invalid(format!(
            "{path:?}: `name` and `description` are required"
        )));
    }
    Ok(Skill {
        name,
        description,
        aliases,
        path: path.to_path_buf(),
        body: body.to_string(),
        source,
    })
}

fn split_front_matter(contents: &str) -> (&str, &str) {
    let trimmed = contents.trim_start_matches('\u{feff}');
    if !trimmed.starts_with("---") {
        return ("", contents);
    }
    let rest = &trimmed[3..];
    let end = rest.find("\n---");
    match end {
        Some(index) => {
            let front = &rest[..index];
            let body = &rest[index + 4..];
            (front.trim(), body.trim_start_matches('\n'))
        }
        None => ("", contents),
    }
}

/// Render a bounded index (name + description) for prompt injection.
pub fn render_index(skills: &[Skill], max_bytes: usize) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut output = String::from("Available skills (use the `skill` tool to load one):\n");
    for skill in skills {
        let line = format!("- {}: {}\n", skill.name, skill.description);
        if output.len() + line.len() > max_bytes {
            output.push_str("- (additional skills omitted)\n");
            break;
        }
        output.push_str(&line);
    }
    output
}

pub fn load_skill(skills: &[Skill], name: &str) -> Result<Skill, SkillError> {
    if let Some(skill) = skills.iter().find(|skill| skill.name == name) {
        return Ok(skill.clone());
    }
    skills
        .iter()
        .find(|skill| skill.aliases.iter().any(|alias| alias == name))
        .cloned()
        .ok_or_else(|| SkillError::NotFound(name.to_string()))
}

/// Default skill directories: user then project.
pub fn default_skill_dirs(workspace_root: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("PHOENIX_HOME") {
        dirs.push(PathBuf::from(home).join("skills"));
    } else if let Ok(appdata) = std::env::var("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("phoenix").join("skills"));
    } else if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        dirs.push(PathBuf::from(xdg).join("phoenix").join("skills"));
    } else if let Ok(home) = std::env::var("HOME") {
        dirs.push(
            PathBuf::from(home)
                .join(".config")
                .join("phoenix")
                .join("skills"),
        );
    }
    if let Some(root) = workspace_root {
        dirs.push(root.join(".phoenix").join("skills"));
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn discovers_and_loads_skills() {
        let temp = TempDir::new().unwrap();
        let skill_dir = temp.path().join("skills").join("demo");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: a demo skill\naliases: [d, showcase]\n---\n# Demo\nhello\n",
        )
        .unwrap();
        let skills = discover_skills(&[temp.path().join("skills")]);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "demo");
        assert!(skills[0].body.contains("hello"));
        assert_eq!(skills[0].aliases, vec!["d", "showcase"]);
        let loaded = load_skill(&skills, "demo").unwrap();
        assert_eq!(loaded.description, "a demo skill");
        // A skill can also be addressed by one of its aliases.
        assert_eq!(load_skill(&skills, "d").unwrap().name, "demo");
        assert_eq!(load_skill(&skills, "showcase").unwrap().name, "demo");
        assert!(load_skill(&skills, "missing").is_err());
        let index = render_index(&skills, 1024);
        assert!(index.contains("demo"));
    }
}
