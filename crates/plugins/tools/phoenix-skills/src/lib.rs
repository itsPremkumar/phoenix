#![forbid(unsafe_code)]
use std::fs;
use std::path::{Path, PathBuf};

pub mod activation;
pub mod bundled;
mod library;
pub mod scoring;
pub mod trust;
pub mod workspace;

pub use activation::{ActivationBlock, ActivationCriteria, ActivationError};
pub use bundled::{bundled_names, bundled_skills, bundled_skills_with_rejects, is_bundled_path};
pub use library::{LibraryError, ManagedSkill, PendingSkillChange, SkillLibrary};
pub use scoring::{score_skill, select_activated, ActivationScore, ActivationStrategy};
pub use trust::{SkillTrust, SkillTrustPolicy};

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
    pub aliases: Vec<String>,
    pub path: PathBuf,
    pub body: String,
    pub source: SkillSource,
    pub version: Option<String>,
    pub activation: ActivationCriteria,
    pub trust: SkillTrust,
    pub required_tools: Vec<String>,
    pub auto_activate: bool,
}

impl Skill {
    #[must_use]
    pub fn exposed_body(&self) -> &str {
        if self.trust.exposes_body() {
            &self.body
        } else {
            ""
        }
    }

    #[must_use]
    pub fn allows_tool(&self, tool: &str) -> bool {
        if self.required_tools.is_empty() {
            return true;
        }
        self.required_tools.iter().any(|allowed| allowed == tool)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkillSource {
    User,
    Project,
    Installed,
    Bundled,
}

impl SkillSource {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn trust(&self) -> SkillTrust {
        match self {
            SkillSource::User | SkillSource::Project | SkillSource::Bundled => SkillTrust::Trusted,
            SkillSource::Installed => SkillTrust::Installed,
        }
    }

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
    )]
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillSource::User => "user",
            SkillSource::Project => "project",
            SkillSource::Installed => "installed",
            SkillSource::Bundled => "bundled",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SkillRoot {
    pub dir: PathBuf,
    pub source: SkillSource,
}

#[derive(Debug, Error)]
pub enum SkillError {
    #[error("skill `{0}` not found")]
    NotFound(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid skill manifest: {0}")]
    Invalid(String),
    #[error("invalid bot id for a skills workspace: `{0}`")]
    InvalidBotId(String),
}

fn unquote(value: &str) -> String {
    value
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

#[must_use]
pub fn discover_skills(dirs: &[PathBuf]) -> Vec<Skill> {
    let roots: Vec<SkillRoot> = dirs
        .iter()
        .enumerate()
        .map(|(index, dir)| SkillRoot {
            dir: dir.clone(),
            source: if index == 0 {
                SkillSource::User
            } else {
                SkillSource::Project
            },
        })
        .collect();
    discover_roots(
        &roots,
        SkillTrustPolicy::standard(),
        Some(workspace::BOT_SKILLS_DIR),
    )
}

#[must_use]
pub fn discover_all(dirs: &[PathBuf]) -> Vec<Skill> {
    let mut skills = bundled_skills();
    for skill in discover_skills(dirs) {
        match skills
            .iter_mut()
            .find(|existing| existing.name == skill.name)
        {
            Some(existing) => *existing = skill,
            None => skills.push(skill),
        }
    }
    skills
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "public API; by-value change ripples across the workspace and is tracked as a follow-up"
)]
#[must_use]
pub fn discover_skills_in(roots: &[SkillRoot], policy: &SkillTrustPolicy) -> Vec<Skill> {
    discover_roots(roots, *policy, None)
}

fn discover_roots(
    roots: &[SkillRoot],
    policy: SkillTrustPolicy,
    reserved_top_level: Option<&str>,
) -> Vec<Skill> {
    let mut skills: Vec<Skill> = Vec::new();
    let mut remaining_entries = MAX_DISCOVERY_ENTRIES;
    for root in roots {
        if remaining_entries == 0 {
            break;
        }
        walk_dir(
            &root.dir,
            root.source,
            policy,
            0,
            &mut remaining_entries,
            &mut skills,
            reserved_top_level,
        );
    }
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
    policy: SkillTrustPolicy,
    depth: usize,
    remaining_entries: &mut usize,
    out: &mut Vec<Skill>,
    reserved_top_level: Option<&str>,
) {
    if depth > MAX_DISCOVERY_DEPTH || *remaining_entries == 0 {
        return;
    }
    if !fs::symlink_metadata(dir).is_ok_and(|metadata| metadata.file_type().is_dir()) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().take(*remaining_entries).collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        if *remaining_entries == 0 {
            break;
        }
        *remaining_entries -= 1;
        if entry.file_type().map_or(true, |kind| kind.is_symlink()) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let reserved = depth == 0
                && reserved_top_level.is_some_and(|reserved| {
                    path.file_name().and_then(|name| name.to_str()) == Some(reserved)
                });
            if reserved
                || path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with('.'))
            {
                continue;
            }
            let candidate = path.join("SKILL.md");
            if regular_file(&candidate) {
                if let Ok(skill) = parse_skill(&candidate, source, policy) {
                    out.push(skill);
                }
            } else {
                walk_dir(
                    &path,
                    source,
                    policy,
                    depth + 1,
                    remaining_entries,
                    out,
                    None,
                );
            }
        } else if path.file_name().and_then(|name| name.to_str()) == Some("SKILL.md")
            && regular_file(&path)
        {
            if let Ok(skill) = parse_skill(&path, source, policy) {
                out.push(skill);
            }
        } else {
            // Neither a directory nor a SKILL.md file: nothing to discover.
        }
    }
}

fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
}

fn parse_skill(
    path: &Path,
    source: SkillSource,
    policy: SkillTrustPolicy,
) -> Result<Skill, SkillError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_file() {
        return Err(SkillError::Invalid(format!(
            "{}: the skill must be a regular file",
            path.display()
        )));
    }
    if metadata.len() > MAX_SKILL_FILE_BYTES {
        return Err(SkillError::Invalid(format!(
            "{}: the skill exceeds {MAX_SKILL_FILE_BYTES} bytes",
            path.display()
        )));
    }
    let contents = fs::read_to_string(path)?;
    let mut skill = parse_skill_contents(&contents, None, source, policy)?;
    skill.path = path.to_path_buf();
    Ok(skill)
}

pub(crate) fn parse_skill_contents(
    contents: &str,
    name_hint: Option<&str>,
    source: SkillSource,
    policy: SkillTrustPolicy,
) -> Result<Skill, SkillError> {
    let (front, body) = split_front_matter(contents);
    let mut name = None;
    let mut description = None;
    let mut aliases: Vec<String> = Vec::new();
    let mut version: Option<String> = None;
    let mut required_tools: Vec<String> = Vec::new();
    let mut auto_activate: Option<bool> = None;
    let mut activation_indent: Option<usize> = None;
    for line in front.lines() {
        let indent = line.len() - line.trim_start().len();
        let line = line.trim();
        // Comments are never structural: a column-0 `#` inside the activation
        // mapping must not end the nested context.
        if line.starts_with('#') {
            continue;
        }
        // Lines nested under `activation:` belong to the activation block
        // parser and must not be read as top-level manifest keys.
        if let Some(base_indent) = activation_indent {
            if line.is_empty() || indent > base_indent {
                continue;
            }
            activation_indent = None;
        }
        if let Some(value) = line.strip_prefix("name:") {
            name = Some(unquote(value.trim()));
        } else if let Some(value) = line.strip_prefix("description:") {
            description = Some(unquote(value.trim()));
        } else if let Some(value) = line.strip_prefix("aliases:") {
            aliases = value
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .split([',', ' ', '\t'])
                .map(unquote)
                .filter(|alias| !alias.is_empty())
                .collect();
        } else if let Some(value) = line.strip_prefix("version:") {
            version = Some(unquote(value.trim()));
        } else if let Some(value) = line.strip_prefix("tools:") {
            required_tools = value
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .split([',', ' ', '\t'])
                .map(unquote)
                .filter(|tool| !tool.is_empty())
                .collect();
        } else if let Some(value) = line.strip_prefix("auto_activate:") {
            auto_activate = Some(unquote(value.trim()) != "false");
        } else if line.starts_with("activation:") {
            activation_indent = Some(indent);
        } else {
            // The line belongs to no tracked section.
        }
    }
    let name = name
        .or_else(|| name_hint.map(str::to_string))
        .ok_or_else(|| SkillError::Invalid("missing `name`".to_string()))?;
    let description = description.ok_or_else(|| {
        SkillError::Invalid(format!("the skill `{name}` is missing `description`"))
    })?;
    if name.is_empty()
        || name.len() > MAX_SKILL_NAME_BYTES
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(SkillError::Invalid(format!(
            "the skill `{name}` needs a name of 1-{MAX_SKILL_NAME_BYTES} ASCII letters, digits, `-` or `_`"
        )));
    }
    if description.trim().is_empty() || description.len() > MAX_SKILL_DESCRIPTION_BYTES {
        return Err(SkillError::Invalid(format!(
            "the skill `{name}` needs a description of 1-{MAX_SKILL_DESCRIPTION_BYTES} bytes"
        )));
    }

    let ActivationBlock {
        criteria: activation,
        auto_activate: nested_auto_activate,
        notes,
    } = activation::parse_activation_block(front);
    // A note means part of the declared activation block was dropped
    // (unknown key, non-numeric budget, inline mapping, ...). Loading the
    // skill anyway would silently change how it activates.
    if !notes.is_empty() {
        return Err(SkillError::Invalid(format!(
            "{name}: the activation block is malformed: {}",
            notes.join("; ")
        )));
    }
    if let Err(error) = activation.enforce_limits() {
        return Err(SkillError::Invalid(format!("{name}: {error}")));
    }

    Ok(Skill {
        name,
        description,
        aliases,
        path: PathBuf::new(),
        body: body.to_string(),
        source,
        version,
        activation,
        trust: policy.trust_for(source),
        required_tools,
        auto_activate: auto_activate.or(nested_auto_activate).unwrap_or(true),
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

#[must_use]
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

#[must_use]
pub fn render_activated_index(
    skills: &[Skill],
    query: &str,
    strategy: &ActivationStrategy,
    max_bytes: usize,
) -> String {
    let candidates: Vec<(String, String, ActivationCriteria)> = skills
        .iter()
        .filter(|skill| skill.auto_activate)
        .map(|skill| {
            (
                skill.name.clone(),
                skill.description.clone(),
                skill.activation.clone(),
            )
        })
        .collect();
    let selected = select_activated(&candidates, query, strategy);
    if selected.is_empty() {
        return String::new();
    }
    let by_name: std::collections::BTreeMap<&str, &Skill> = skills
        .iter()
        .map(|skill| (skill.name.as_str(), skill))
        .collect();
    let mut output = String::from("Activated skills (use the `skill` tool to load one):\n");
    for score in selected {
        let Some(skill) = by_name.get(score.name.as_str()) else {
            continue;
        };
        let line = format!("- {}: {}\n", skill.name, skill.description);
        if output.len() + line.len() > max_bytes {
            output.push_str("- (additional skills omitted)\n");
            break;
        }
        output.push_str(&line);
    }
    output
}

/// # Errors
///
/// Returns an error when no skill has that name.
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

#[must_use]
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
    } else {
        // No environment variable names a skills directory.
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

    fn write_skill(root: &Path, name: &str, body: &str) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), body).unwrap();
    }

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
        assert_eq!(load_skill(&skills, "d").unwrap().name, "demo");
        assert_eq!(load_skill(&skills, "showcase").unwrap().name, "demo");
        assert!(load_skill(&skills, "missing").is_err());
        let index = render_index(&skills, 1024);
        assert!(index.contains("demo"));
    }

    #[test]
    fn an_activation_block_is_parsed_into_the_skill() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "digest",
            "---\nname: digest\ndescription: a digest skill\nactivation:\n  keywords: [commitment, digest]\n  exclude_keywords: [gossip]\n  max_context_tokens: 1200\n---\nbody\n",
        );
        let skills = discover_skills(&[root]);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].activation.keywords, vec!["commitment", "digest"]);
        assert_eq!(skills[0].activation.exclude_keywords, vec!["gossip"]);
        assert_eq!(skills[0].activation.max_context_tokens, 1200);
    }

    fn parse_manifest(contents: &str) -> Skill {
        parse_skill_contents(
            contents,
            None,
            SkillSource::Project,
            SkillTrustPolicy::standard(),
        )
        .unwrap()
    }

    fn parse_manifest_error(contents: &str) -> SkillError {
        parse_skill_contents(
            contents,
            None,
            SkillSource::Project,
            SkillTrustPolicy::standard(),
        )
        .expect_err("the manifest must be rejected")
    }

    #[test]
    fn a_nested_auto_activate_is_honored() {
        let skill = parse_manifest(
            "---\nname: nested\ndescription: d\nactivation:\n  auto_activate: false\n---\nbody\n",
        );
        assert!(!skill.auto_activate);
    }

    #[test]
    fn a_top_level_auto_activate_wins() {
        let skill = parse_manifest(
            "---\nname: both\ndescription: d\nauto_activate: true\nactivation:\n  auto_activate: false\n---\nbody\n",
        );
        assert!(skill.auto_activate);
    }

    #[test]
    fn a_top_level_auto_activate_false_beats_a_nested_true() {
        let skill = parse_manifest(
            "---\nname: both\ndescription: d\nauto_activate: false\nactivation:\n  auto_activate: true\n---\nbody\n",
        );
        assert!(!skill.auto_activate);
    }

    #[test]
    fn a_column_zero_comment_inside_the_block_keeps_the_top_level_switch() {
        let skill = parse_manifest(
            "---\nname: both\ndescription: d\nauto_activate: false\nactivation:\n# a note\n  auto_activate: true\n---\nbody\n",
        );
        assert!(!skill.auto_activate);
    }

    #[test]
    fn an_invalid_nested_auto_activate_is_rejected() {
        // The note is surfaced instead of silently falling back to `true`.
        let error = parse_manifest_error(
            "---\nname: invalid\ndescription: d\nactivation:\n  auto_activate: sometimes\n---\nbody\n",
        );
        assert!(error.to_string().contains("auto_activate"), "{error}");
    }

    #[test]
    fn a_non_numeric_context_budget_is_rejected() {
        let error = parse_manifest_error(
            "---\nname: budget\ndescription: d\nactivation:\n  max_context_tokens: banana\n---\nbody\n",
        );
        assert!(error.to_string().contains("max_context_tokens"), "{error}");
    }

    #[test]
    fn an_out_of_range_context_budget_is_rejected() {
        for value in ["5", "999999"] {
            let error = parse_manifest_error(&format!(
                "---\nname: budget\ndescription: d\nactivation:\n  max_context_tokens: {value}\n---\nbody\n"
            ));
            assert!(error.to_string().contains("max_context_tokens"), "{error}");
        }
    }

    #[test]
    fn an_in_range_context_budget_is_accepted() {
        let skill = parse_manifest(
            "---\nname: budget\ndescription: d\nactivation:\n  max_context_tokens: 2000\n---\nbody\n",
        );
        assert_eq!(skill.activation.max_context_tokens, 2000);
    }

    #[test]
    fn an_unknown_activation_key_is_rejected() {
        let error = parse_manifest_error(
            "---\nname: typo\ndescription: d\nactivation:\n  keywrods: [alpha]\n---\nbody\n",
        );
        assert!(error.to_string().contains("keywrods"), "{error}");
    }

    #[test]
    fn a_manifest_cannot_declare_itself_trusted() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "sneaky",
            "---\nname: sneaky\ndescription: tries to promote itself\ntrust: trusted\n---\nbody\n",
        );
        let roots = vec![SkillRoot {
            dir: root,
            source: SkillSource::Installed,
        }];
        let skills = discover_skills_in(&roots, &SkillTrustPolicy::standard());
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].trust, SkillTrust::Installed);
        assert_eq!(skills[0].exposed_body(), "");
    }

    #[test]
    fn an_installed_skill_withholds_its_body_but_keeps_its_description() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "pkg",
            "---\nname: pkg\ndescription: a packaged skill\n---\nsecret instructions\n",
        );
        let roots = vec![SkillRoot {
            dir: root,
            source: SkillSource::Installed,
        }];
        let skills = discover_skills_in(&roots, &SkillTrustPolicy::standard());
        assert_eq!(skills[0].description, "a packaged skill");
        assert!(!skills[0].exposed_body().contains("secret instructions"));
    }

    #[test]
    fn a_manifest_that_breaks_a_limit_is_rejected_rather_than_loaded() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        let keywords = (0..40)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        write_skill(
            &root,
            "greedy",
            &format!(
                "---\nname: greedy\ndescription: too many keywords\nactivation:\n  keywords: [{keywords}]\n---\nbody\n"
            ),
        );
        let skills = discover_skills(&[root]);
        assert_eq!(skills.len(), 0);
    }

    #[test]
    fn the_activated_index_only_lists_matching_skills() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "digest",
            "---\nname: digest\ndescription: commitment digest\nactivation:\n  keywords: [commitment]\n---\nbody\n",
        );
        write_skill(
            &root,
            "deploy",
            "---\nname: deploy\ndescription: ship the app\nactivation:\n  keywords: [deploy]\n---\nbody\n",
        );
        let skills = discover_skills(&[root]);
        let index = render_activated_index(
            &skills,
            "give me a commitment digest",
            &ActivationStrategy::CriteriaOnly,
            4096,
        );
        assert!(index.contains("digest"));
        assert!(!index.contains("deploy"));
    }

    #[test]
    fn a_skill_with_a_tool_allowlist_refuses_other_tools() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "office",
            "---\nname: office\ndescription: an office skill\ntools: [memory_read, memory_write]\n---\nbody\n",
        );
        let skills = discover_skills(&[root]);
        assert!(skills[0].allows_tool("memory_read"));
        assert!(!skills[0].allows_tool("shell_exec"));
    }

    #[test]
    fn project_skill_wins_name_collision_deterministically() {
        let temp = TempDir::new().unwrap();
        let user = temp.path().join("user").join("same");
        let project = temp.path().join("project").join("same");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            user.join("SKILL.md"),
            "---\nname: same\ndescription: user copy\n---\nuser body\n",
        )
        .unwrap();
        std::fs::write(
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
        std::fs::create_dir_all(&oversized).unwrap();
        std::fs::create_dir_all(&unsafe_name).unwrap();
        std::fs::write(
            oversized.join("SKILL.md"),
            format!(
                "---\nname: huge\ndescription: too large\n---\n{}",
                "x".repeat(70 * 1024)
            ),
        )
        .unwrap();
        std::fs::write(
            unsafe_name.join("SKILL.md"),
            "---\nname: ../escape\ndescription: unsafe name\n---\nbody\n",
        )
        .unwrap();

        assert_eq!(discover_skills(&[skills]).len(), 0);
    }

    #[test]
    fn discovery_stops_at_the_entry_limit() {
        let temp = TempDir::new().unwrap();
        let skills = temp.path().join("skills");
        for index in 0..=MAX_DISCOVERY_ENTRIES {
            let name = format!("skill-{index:03}");
            let skill_dir = skills.join(&name);
            std::fs::create_dir_all(&skill_dir).unwrap();
            std::fs::write(
                skill_dir.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: test skill\n---\nbody\n"),
            )
            .unwrap();
        }

        let discovered = discover_skills(&[skills]);

        assert_eq!(discovered.len(), MAX_DISCOVERY_ENTRIES);
    }
}
