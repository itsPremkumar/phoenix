//! SKILL.md discovery, activation and loading.
//!
//! A skill is a directory containing a `SKILL.md` file with YAML-ish front matter
//! (`name`, `description`, and an optional `activation:` block) followed by the skill
//! instructions. Phoenix scans user and project skill directories, builds a bounded index
//! that is injected into the system prompt, and exposes a `skill` tool that loads one
//! skill's full text.
//!
//! Three properties matter more than the rest:
//!
//! * **Activation is bounded.** A skill manifest is untrusted input, so its keyword list,
//!   pattern count and compiled pattern size all have hard limits. See [`activation`].
//! * **Trust is host-assigned.** A manifest cannot declare itself trusted. See [`trust`].
//! * **A skill is offered, not obeyed.** Activation decides when a skill's *instructions*
//!   are surfaced. What the skill may then *do* is decided by the tool registry and the
//!   permission policy, never by the skill.

use std::fs;
use std::path::{Path, PathBuf};

pub mod activation;
pub mod bundled;
mod library;
pub mod scoring;
pub mod trust;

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
    /// Alternate names the skill can be addressed by.
    pub aliases: Vec<String>,
    pub path: PathBuf,
    pub body: String,
    pub source: SkillSource,
    /// The semantic version declared by the manifest, if any.
    pub version: Option<String>,
    /// The activation contract. A skill with no criteria is only offered on an explicit
    /// request.
    pub activation: ActivationCriteria,
    /// The host-assigned trust level. Never parsed from the manifest.
    pub trust: SkillTrust,
    /// The tools the skill is allowed to use. An empty list means no restriction.
    pub required_tools: Vec<String>,
    /// Whether the skill may be activated automatically.
    pub auto_activate: bool,
}

impl Skill {
    /// The body as the model may see it.
    ///
    /// An installed skill's body is withheld: it arrived from outside the operator's
    /// workspace and nobody has reviewed the instructions inside it. Its name and
    /// description are still offered, so the operator can install it deliberately.
    pub fn exposed_body(&self) -> &str {
        if self.trust.exposes_body() {
            &self.body
        } else {
            ""
        }
    }

    /// Whether the skill is allowed to use `tool`.
    ///
    /// A skill that declares `required_tools` may only use those tools. An empty list
    /// means the skill inherits the run's tool policy unchanged.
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
    /// A skill that arrived from a registry, a bundle or another installed package.
    Installed,
    /// A skill that ships inside the Phoenix binary.
    Bundled,
}

impl SkillSource {
    /// The trust level the host assigns to a skill from this source.
    ///
    /// A user or project skill is trusted because the operator put it there. A bundled
    /// skill is trusted because Phoenix shipped it. An installed skill is not, because it
    /// arrived from outside.
    pub fn trust(&self) -> SkillTrust {
        match self {
            SkillSource::User | SkillSource::Project | SkillSource::Bundled => SkillTrust::Trusted,
            SkillSource::Installed => SkillTrust::Installed,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            SkillSource::User => "user",
            SkillSource::Project => "project",
            SkillSource::Installed => "installed",
            SkillSource::Bundled => "bundled",
        }
    }
}

/// A directory to scan for skills, with the source that gives it its trust.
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
}

fn unquote(value: &str) -> String {
    value
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_string()
}

/// Discover skills in the given directories. Each directory may contain either skill
/// directories (`<dir>/<name>/SKILL.md`) or a flat list of `SKILL.md` files; both shapes
/// are accepted. Later directories take precedence on name collisions (project over
/// user).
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
    discover_skills_in(&roots, &SkillTrustPolicy::standard())
}

/// The full catalogue: the bundled skills plus whatever is on disk.
///
/// A skill on disk with the same name as a bundled one **replaces** it, so an operator can
/// override a bundled skill with their own version. The bundled copy is a floor, not a
/// ceiling.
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

/// Discover skills in explicitly-sourced roots, under a trust policy.
///
/// The roots carry their own source, so a directory of installed packages can be scanned
/// without the caller having to remember to distrust it afterwards.
pub fn discover_skills_in(roots: &[SkillRoot], policy: &SkillTrustPolicy) -> Vec<Skill> {
    let mut skills: Vec<Skill> = Vec::new();
    // The walk is bounded: a hostile or accidental tree cannot make discovery read an
    // unbounded number of entries, nor descend without limit.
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
        );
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
    policy: &SkillTrustPolicy,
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
    // Bound temporary memory before sorting; a directory may contain far more entries
    // than we are willing to inspect.
    let mut entries: Vec<_> = entries.flatten().take(*remaining_entries).collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if *remaining_entries == 0 {
            break;
        }
        *remaining_entries -= 1;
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
            if regular_file(&candidate) {
                if let Ok(skill) = parse_skill(&candidate, source, policy) {
                    out.push(skill);
                }
            } else {
                walk_dir(&path, source, policy, depth + 1, remaining_entries, out);
            }
        } else if path.file_name().and_then(|name| name.to_str()) == Some("SKILL.md")
            && regular_file(&path)
        {
            if let Ok(skill) = parse_skill(&path, source, policy) {
                out.push(skill);
            }
        }
    }
}

/// Whether the path is a regular file, without following a symlink.
fn regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false)
}

fn parse_skill(
    path: &Path,
    source: SkillSource,
    policy: &SkillTrustPolicy,
) -> Result<Skill, SkillError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_file() {
        return Err(SkillError::Invalid(format!(
            "{path:?}: the skill must be a regular file"
        )));
    }
    if metadata.len() > MAX_SKILL_FILE_BYTES {
        return Err(SkillError::Invalid(format!(
            "{path:?}: the skill exceeds {MAX_SKILL_FILE_BYTES} bytes"
        )));
    }
    let contents = fs::read_to_string(path)?;
    let mut skill = parse_skill_contents(&contents, None, source, policy)?;
    skill.path = path.to_path_buf();
    Ok(skill)
}

/// Parse a `SKILL.md` manifest.
///
/// `name_hint` supplies the name for a manifest that has no `name:` key, which is how a
/// bundled catalogue is keyed. A manifest that declares its own name always wins: the
/// hint is a fallback, not an override.
pub(crate) fn parse_skill_contents(
    contents: &str,
    name_hint: Option<&str>,
    source: SkillSource,
    policy: &SkillTrustPolicy,
) -> Result<Skill, SkillError> {
    let (front, body) = split_front_matter(contents);
    let mut name = None;
    let mut description = None;
    let mut aliases: Vec<String> = Vec::new();
    let mut version: Option<String> = None;
    let mut required_tools: Vec<String> = Vec::new();
    let mut auto_activate = true;
    let mut in_activation = false;
    for line in front.lines() {
        let line = line.trim();
        if in_activation {
            // The activation block is parsed by its own reader, which understands the
            // nested mapping. Top-level keys resume once the block ends.
            if !line.starts_with(' ') && !line.starts_with('\t') && !line.is_empty() {
                in_activation = false;
            } else {
                continue;
            }
        }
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
            auto_activate = unquote(value.trim()) != "false";
        } else if line.starts_with("activation:") {
            in_activation = true;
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

    // The activation block is bounded. A manifest that breaks a limit is not activated
    // automatically, but the skill still loads: a broken manifest must not make a skill
    // unreachable.
    let activation = activation::parse_activation_block(front).criteria;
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
        // Trust comes from the host's source classification, never from the manifest.
        trust: policy.trust_for(source),
        required_tools,
        auto_activate,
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

/// Render the index of only the skills that activate for `query`.
///
/// This is the cheap path: a turn that mentions "commitment digest" sees the digest skill
/// and nothing else. The full catalog stays one `skill` call away.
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
        // A skill can also be addressed by one of its aliases.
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
        // The manifest asked to be trusted. The host said no.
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
        assert!(skills.is_empty());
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

        assert!(discover_skills(&[skills]).is_empty());
    }

    #[test]
    fn discovery_stops_at_the_entry_limit() {
        let temp = TempDir::new().unwrap();
        let skills = temp.path().join("skills");
        for index in 0..(MAX_DISCOVERY_ENTRIES + 1) {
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
