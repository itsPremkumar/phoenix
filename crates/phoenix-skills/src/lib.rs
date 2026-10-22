//! SKILL.md discovery and loading (Codex-style skills).
//!
//! A skill is a directory containing a `SKILL.md` file with YAML-ish front matter
//! (`name`, `description`) followed by the skill instructions. Phoenix scans user
//! and project skill directories, builds a bounded index that is injected into the
//! system prompt, and exposes a `skill` tool that loads one skill's full text.

use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

const MAX_DISCOVERY_ENTRIES: usize = 512;
const MAX_DISCOVERY_DEPTH: usize = 8;
const MAX_SKILL_FILE_BYTES: u64 = 64 * 1024;
const MAX_SKILL_NAME_BYTES: usize = 64;
const MAX_SKILL_DESCRIPTION_BYTES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub body: String,
    pub source: SkillSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillSource {
    User,
    Project,
    Database,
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
    let mut remaining_entries = MAX_DISCOVERY_ENTRIES;
    for (index, dir) in dirs.iter().enumerate() {
        if remaining_entries == 0 {
            break;
        }
        let source = if index == 0 {
            SkillSource::User
        } else {
            SkillSource::Project
        };
        walk_dir(dir, source, 0, &mut remaining_entries, &mut skills);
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

fn walk_dir(
    dir: &Path,
    source: SkillSource,
    depth: usize,
    remaining_entries: &mut usize,
    out: &mut Vec<Skill>,
) {
    if depth > MAX_DISCOVERY_DEPTH || *remaining_entries == 0 {
        return;
    }
    if !fs::symlink_metadata(dir)
        .map(|metadata| metadata.file_type().is_dir())
        .unwrap_or(false)
    {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    // Bound temporary memory before sorting; directories may contain far more entries than we
    // are willing to inspect.
    let mut entries: Vec<_> = entries.flatten().take(*remaining_entries).collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if *remaining_entries == 0 {
            break;
        }
        *remaining_entries -= 1;
        let path = entry.path();
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        // Avoid following links: a user skill tree may contain cycles or point outside its root.
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let candidate = path.join("SKILL.md");
            if regular_file(&candidate) {
                if let Ok(skill) = parse_skill(&candidate, source) {
                    out.push(skill);
                }
            } else {
                walk_dir(&path, source, depth + 1, remaining_entries, out);
            }
        } else if file_type.is_file()
            && path.file_name().and_then(|name| name.to_str()) == Some("SKILL.md")
        {
            if let Ok(skill) = parse_skill(&path, source) {
                out.push(skill);
            }
        }
    }
}

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false)
}

fn parse_skill(path: &Path, source: SkillSource) -> Result<Skill, SkillError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_file() {
        return Err(SkillError::Invalid(format!(
            "{path:?}: skill must be a regular file"
        )));
    }
    if metadata.len() > MAX_SKILL_FILE_BYTES {
        return Err(SkillError::Invalid(format!(
            "{path:?}: skill exceeds {MAX_SKILL_FILE_BYTES} bytes"
        )));
    }
    let contents = fs::read_to_string(path)?;
    let (front, body) = split_front_matter(&contents);
    let mut name = None;
    let mut description = None;
    for line in front.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("name:") {
            name = Some(unquote(value.trim()));
        } else if let Some(value) = line.strip_prefix("description:") {
            description = Some(unquote(value.trim()));
        }
    }
    let name = name.ok_or_else(|| SkillError::Invalid(format!("{path:?}: missing `name`")))?;
    let description = description
        .ok_or_else(|| SkillError::Invalid(format!("{path:?}: missing `description`")))?;
    if name.is_empty()
        || name.len() > MAX_SKILL_NAME_BYTES
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        || description.trim().is_empty()
        || description.len() > MAX_SKILL_DESCRIPTION_BYTES
    {
        return Err(SkillError::Invalid(format!(
            "{path:?}: `name` must be a 1–{MAX_SKILL_NAME_BYTES} byte ASCII identifier and `description` must be 1–{MAX_SKILL_DESCRIPTION_BYTES} bytes"
        )));
    }
    Ok(Skill {
        name,
        description,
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
    skills
        .iter()
        .find(|skill| skill.name == name)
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
            "---\nname: demo\ndescription: a demo skill\n---\n# Demo\nhello\n",
        )
        .unwrap();
        let skills = discover_skills(&[temp.path().join("skills")]);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "demo");
        assert!(skills[0].body.contains("hello"));
        let loaded = load_skill(&skills, "demo").unwrap();
        assert_eq!(loaded.description, "a demo skill");
        let index = render_index(&skills, 1024);
        assert!(index.contains("demo"));
    }

    #[test]
    fn project_skill_wins_name_collision_deterministically() {
        let temp = TempDir::new().unwrap();
        let user = temp.path().join("user").join("same");
        let project = temp.path().join("project").join("same");
        fs::create_dir_all(&user).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(
            user.join("SKILL.md"),
            "---\nname: same\ndescription: user copy\n---\nuser body\n",
        )
        .unwrap();
        fs::write(
            project.join("SKILL.md"),
            "---\nname: same\ndescription: project copy\n---\nproject body\n",
        )
        .unwrap();

        let skills = discover_skills(&[temp.path().join("user"), temp.path().join("project")]);

        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].source, SkillSource::Project);
        assert!(skills[0].body.contains("project body"));
    }

    #[test]
    fn rejects_oversized_and_unsafe_skill_manifests() {
        let temp = TempDir::new().unwrap();
        let skills = temp.path().join("skills");
        let oversized = skills.join("oversized");
        let unsafe_name = skills.join("unsafe");
        fs::create_dir_all(&oversized).unwrap();
        fs::create_dir_all(&unsafe_name).unwrap();
        fs::write(
            oversized.join("SKILL.md"),
            format!(
                "---\nname: huge\ndescription: too large\n---\n{}",
                "x".repeat(70 * 1024)
            ),
        )
        .unwrap();
        fs::write(
            unsafe_name.join("SKILL.md"),
            "---\nname: ../escape\ndescription: unsafe name\n---\nbody\n",
        )
        .unwrap();

        assert!(discover_skills(&[skills]).is_empty());
    }

    #[test]
    fn discovery_stops_at_the_entry_limit() {
        let temp = TempDir::new().unwrap();
        let skills = temp.path().join("skills");
        for index in 0..(MAX_DISCOVERY_ENTRIES + 1) {
            let name = format!("skill-{index:03}");
            let skill_dir = skills.join(&name);
            fs::create_dir_all(&skill_dir).unwrap();
            fs::write(
                skill_dir.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: test skill\n---\nbody\n"),
            )
            .unwrap();
        }

        let discovered = discover_skills(&[skills]);

        assert_eq!(discovered.len(), MAX_DISCOVERY_ENTRIES);
    }
}
