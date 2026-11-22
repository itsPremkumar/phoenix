use std::path::PathBuf;
use std::sync::OnceLock;

const BUILTIN_SKILLS: &[(&str, &str)] = &[
    (
        "cost-estimate",
        include_str!("../../../../seed/brain-templates/skills/cost-estimate/SKILL.md"),
    ),
    (
        "security-audit",
        include_str!("../../../../seed/brain-templates/skills/security-audit/SKILL.md"),
    ),
    (
        "repo-audit",
        include_str!("../../../../seed/brain-templates/skills/repo-audit/SKILL.md"),
    ),
    (
        "browser-cdp",
        include_str!("../../../../seed/brain-templates/skills/browser-cdp/SKILL.md"),
    ),
    (
        "a2a-gateway",
        include_str!("../../../../seed/brain-templates/skills/a2a-gateway/SKILL.md"),
    ),
    (
        "dynamic-tools",
        include_str!("../../../../seed/brain-templates/skills/dynamic-tools/SKILL.md"),
    ),
    (
        "github",
        include_str!("../../../../seed/brain-templates/skills/github/SKILL.md"),
    ),
    (
        "multi-agent",
        include_str!("../../../../seed/brain-templates/skills/multi-agent/SKILL.md"),
    ),
];

pub const BUILTIN_SKILLS_FOR_TEST: &[(&str, &str)] = BUILTIN_SKILLS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillSource {
    Builtin,
    User,
}

#[derive(Debug, Clone)]
pub struct Skill {
    pub name: String,
    pub slash_name: String,
    pub description: String,
    pub body: String,
    pub globs: Vec<String>,
    pub review_gate: bool,
    pub source: SkillSource,
}

pub const REVIEW_GATE_REMINDER: &str = "[SKILL REVIEW GATE] This skill declares `review_gate: true`. \
     Present its output (draft, plan, summary) to the user and WAIT for their explicit \
     approval before any side effects — sending, publishing, pushing, deploying, or writing \
     outside the workspace — even if tool auto-approve is on. The user typed the slash \
     because they want to review first; if they had wanted end-to-end execution they would \
     have asked in plain words.";

impl Skill {
    pub fn parse(name: &str, raw: &str, source: SkillSource) -> Result<Self, String> {
        let raw = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
        let normalised = raw.replace("\r\n", "\n");
        let (frontmatter, body) = split_frontmatter(&normalised)
            .ok_or_else(|| format!("skill '{name}': missing or malformed frontmatter"))?;

        let mut fm_name: Option<String> = None;
        let mut fm_description: Option<String> = None;
        let mut fm_review_gate = false;
        let mut fm_globs: Vec<String> = Vec::new();

        let mut open_key: Option<String> = None;

        for line in frontmatter.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }

            let indent = line.len() - line.trim_start().len();
            if indent > 0 && trimmed.starts_with('-') && open_key.as_deref() == Some("globs") {
                let item = trimmed[1..].trim().trim_matches('"').trim_matches('\'');
                if !item.is_empty() {
                    fm_globs.push(item.to_string());
                }
                continue;
            }
            if indent > 0 && trimmed.starts_with('-') {
                continue;
            }
            if indent > 0 {
                open_key = None;
                continue;
            }

            open_key = None;

            let Some((key, value)) = trimmed.split_once(':') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            let value = value.trim_matches('"').trim_matches('\'');

            match key {
                "name" => fm_name = Some(value.to_string()),
                "description" => fm_description = Some(value.to_string()),
                "review_gate" => {
                    fm_review_gate = matches!(
                        value.to_ascii_lowercase().as_str(),
                        "true" | "yes" | "1" | "on"
                    );
                }
                "globs" => {
                    if value.is_empty() {
                        open_key = Some(key.to_string());
                    } else if let Some(inner) =
                        value.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
                    {
                        for part in inner.split(',') {
                            let item = part.trim().trim_matches('"').trim_matches('\'');
                            if !item.is_empty() {
                                fm_globs.push(item.to_string());
                            }
                        }
                    } else {
                        for part in value.split(',') {
                            let item = part.trim().trim_matches('"').trim_matches('\'');
                            if !item.is_empty() {
                                fm_globs.push(item.to_string());
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let resolved_name = fm_name.unwrap_or_else(|| name.to_string());
        let description = fm_description
            .ok_or_else(|| format!("skill '{name}': frontmatter missing 'description'"))?;
        let slash_name = format!("/{resolved_name}");

        Ok(Self {
            name: resolved_name,
            slash_name,
            description,
            body: body.trim().to_string(),
            globs: fm_globs,
            review_gate: fm_review_gate,
            source,
        })
    }

    pub fn prompt_body(&self) -> String {
        if self.review_gate {
            format!("{REVIEW_GATE_REMINDER}\n\n---\n\n{}", self.body)
        } else {
            self.body.clone()
        }
    }
}

pub(crate) fn split_frontmatter(raw: &str) -> Option<(&str, &str)> {
    let after_open = raw.strip_prefix("---\n")?;

    let close_idx = after_open
        .lines()
        .scan(0usize, |acc, line| {
            let start = *acc;
            *acc += line.len() + 1;
            Some((start, line))
        })
        .find(|(_, line)| line.trim() == "---")
        .map(|(idx, _)| idx)?;

    let frontmatter = &after_open[..close_idx];
    let body_start = (close_idx + 4).min(after_open.len());
    let body = &after_open[body_start..];
    Some((frontmatter, body))
}

pub(crate) fn user_skills_dir() -> PathBuf {
    crate::config::opencrabs_home().join("skills")
}

pub fn load_all_skills() -> Vec<Skill> {
    let mut by_name: std::collections::BTreeMap<String, Skill> = std::collections::BTreeMap::new();

    for (name, raw) in BUILTIN_SKILLS {
        match Skill::parse(name, raw, SkillSource::Builtin) {
            Ok(skill) => {
                by_name.insert(skill.name.clone(), skill);
            }
            Err(e) => {
                tracing::error!("skills: built-in '{name}' failed to parse: {e}");
            }
        }
    }

    let projects_dir = crate::services::ProjectService::projects_dir();
    if let Ok(projects) = std::fs::read_dir(&projects_dir) {
        for project_entry in projects.flatten() {
            let skills_dir = project_entry.path().join("skills");
            if !skills_dir.is_dir() {
                continue;
            }
            if let Ok(entries) = std::fs::read_dir(&skills_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_dir() {
                        continue;
                    }
                    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    let skill_path = path.join("SKILL.md");
                    if !skill_path.exists() {
                        continue;
                    }
                    let raw = match std::fs::read_to_string(&skill_path) {
                        Ok(s) => s,
                        Err(e) => {
                            tracing::warn!(
                                "skills: failed to read project skill '{name}' at {}: {e}",
                                skill_path.display()
                            );
                            continue;
                        }
                    };
                    match Skill::parse(name, &raw, SkillSource::User) {
                        Ok(skill) => {
                            by_name.insert(skill.name.clone(), skill);
                        }
                        Err(e) => {
                            tracing::warn!(
                                "skills: project skill '{name}' has bad frontmatter: {e}"
                            );
                        }
                    }
                }
            }
        }
    }

    let dir = user_skills_dir();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let skill_path = path.join("SKILL.md");
            if !skill_path.exists() {
                continue;
            }
            let raw = match std::fs::read_to_string(&skill_path) {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!(
                        "skills: failed to read user skill '{name}' at {}: {e}",
                        skill_path.display()
                    );
                    continue;
                }
            };
            match Skill::parse(name, &raw, SkillSource::User) {
                Ok(skill) => {
                    by_name.insert(skill.name.clone(), skill);
                }
                Err(e) => {
                    tracing::warn!("skills: user skill '{name}' has bad frontmatter: {e}");
                }
            }
        }
    }

    by_name.into_values().collect()
}

pub fn resolve_skill(name: &str) -> Option<Skill> {
    load_all_skills().into_iter().find(|s| s.name == name)
}

type GlobsCache = std::sync::Mutex<Option<(std::time::Instant, PathBuf, Vec<Skill>)>>;
static GLOBS_CACHE: OnceLock<GlobsCache> = OnceLock::new();

pub fn invalidate_globs_cache() {
    if let Some(cache) = GLOBS_CACHE.get()
        && let Ok(mut guard) = cache.lock()
    {
        *guard = None;
    }
}

pub fn skills_with_globs() -> Vec<Skill> {
    static TTL: std::time::Duration = std::time::Duration::from_secs(60);
    let cache = GLOBS_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    let current_home = crate::config::opencrabs_home();
    let mut guard = cache.lock().expect("skills_with_globs cache poisoned");
    if let Some((at, home, skills)) = guard.as_ref()
        && at.elapsed() < TTL
        && home == &current_home
    {
        return skills.clone();
    }
    let fresh: Vec<Skill> = load_all_skills()
        .into_iter()
        .filter(|s| !s.globs.is_empty())
        .collect();
    *guard = Some((std::time::Instant::now(), current_home, fresh.clone()));
    fresh
}
