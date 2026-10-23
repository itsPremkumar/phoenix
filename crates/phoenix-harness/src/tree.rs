//! The editable component tree (`c1..c8`): read, validate, write, diff -- parameterised by
//! [`SurfaceSpec`].
//!
//! Everything that differs between agent frameworks is *data* on the surface: paths, caps,
//! frontmatter rules, README seeds and the hook schema. The shared logic exists once.
//!
//! The edit contract is **omitted-is-inherited**: a proposal emits only what it changes, and
//! a file it does not mention is inherited unchanged.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};

/// A harness tree: relative path -> file body.
///
/// The map is ordered so that a tree's rendering, its diff and its fingerprint are stable.
pub type HarnessTree = BTreeMap<String, String>;

/// Scripts the runtime already provides in the workspace. A skill may invoke one of these
/// without shipping it.
pub const RESERVED_SCRIPTS: &[&str] = &["read_doc.py", "pack.py", "unpack.py"];

/// The component name grammar: lowercase letters, digits, `_` or `-`.
const NAME: &str = r"[a-z0-9][a-z0-9_\-]*";

/// How a skill's frontmatter `name:` relates to its directory name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillNameRule {
    /// The frontmatter `name:` must equal the directory name, or the skill is dropped
    /// silently at load.
    MustMatch,
    /// The frontmatter `name:` overrides the directory name, so any other value silently
    /// retargets every trigger line that names the directory.
    OverridesDir,
}

impl SkillNameRule {
    /// Parse the on-disk token.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "must_match" => Some(SkillNameRule::MustMatch),
            "overrides_dir" => Some(SkillNameRule::OverridesDir),
            _ => None,
        }
    }

    /// The on-disk token.
    pub fn as_str(&self) -> &'static str {
        match self {
            SkillNameRule::MustMatch => "must_match",
            SkillNameRule::OverridesDir => "overrides_dir",
        }
    }
}

/// The shape of the surface's hooks file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookSchema {
    /// The Claude-Code hook schema: `{"hooks": {"<Event>": [ {"matcher": ..., "hooks": [...]} ]}}`.
    ClaudeCode,
    /// The Phoenix hook schema: `{"hooks": [ <HookConfig>, ... ]}`.
    Phoenix,
}

/// The editable surface of one agent framework: paths, caps and per-surface rules.
#[derive(Debug, Clone)]
pub struct SurfaceSpec {
    /// The surface name. It selects the prompt pack fragment.
    pub name: String,
    /// The files that are always in context.
    pub always_on: Vec<String>,
    /// The character cap on the concatenated always-on text.
    pub always_on_max: usize,
    /// Why the cap exists. Shown to the proposer when it is exceeded.
    pub always_on_cap_reason: String,
    /// The directory holding skills.
    pub skill_dir: String,
    /// How a skill's frontmatter name relates to its directory.
    pub skill_name_rule: SkillNameRule,
    /// How to fix an untriggered skill. `{name}` is substituted.
    pub trigger_hint: String,
    /// The always-on file that receives an auto-generated trigger line.
    pub autotrigger_file: String,
    /// The trigger line template. `{name}` and `{desc}` are substituted.
    pub trigger_line: String,
    /// Whether a sub-agent frontmatter must carry `mode: subagent`.
    pub subagent_requires_mode: bool,
    /// The directory holding plugins, when the framework has them.
    pub plugin_dir: Option<String>,
    /// The hooks file, when the framework has one.
    pub hooks_file: Option<String>,
    /// The hook events the framework dispatches.
    pub hook_events: Vec<String>,
    /// The schema the hooks file must satisfy.
    pub hook_schema: HookSchema,
    /// Whether skill-local scripts are compiled as well as top-level ones.
    pub compile_skill_scripts: bool,
    /// Whether an empty always-on file is a fatal error.
    pub reject_empty_always_on: bool,
    /// Seed files written into a materialised tree (README stubs and the like).
    pub stubs: Vec<(String, String)>,
}

impl SurfaceSpec {
    /// The stub paths, as a set.
    pub fn stub_paths(&self) -> std::collections::BTreeSet<String> {
        self.stubs.iter().map(|(rel, _)| rel.clone()).collect()
    }
}

/// The compiled path patterns for one surface.
#[derive(Debug)]
struct Patterns {
    skill: Regex,
    skill_script: Regex,
    subagent: Regex,
    script: Regex,
    script_ref: Regex,
    plugin: Option<Regex>,
}

fn pattern_cache() -> &'static Mutex<HashMap<(String, String, String), Arc<Patterns>>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String, String), Arc<Patterns>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn patterns(surface: &SurfaceSpec) -> Arc<Patterns> {
    let key = (
        surface.name.clone(),
        surface.skill_dir.clone(),
        surface.plugin_dir.clone().unwrap_or_default(),
    );
    if let Some(found) = pattern_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&key).cloned())
    {
        return found;
    }
    let sd = regex::escape(&surface.skill_dir);
    let compiled = Arc::new(Patterns {
        skill: Regex::new(&format!(r"{sd}/({NAME})/SKILL\.md")).expect("valid skill pattern"),
        skill_script: Regex::new(&format!(r"{sd}/{NAME}/scripts/[A-Za-z0-9_.\-]+"))
            .expect("valid skill script pattern"),
        subagent: Regex::new(&format!(r"sub_agents/({NAME})/AGENT\.md"))
            .expect("valid subagent pattern"),
        script: Regex::new(r"scripts/[a-z0-9_][a-z0-9_]*\.py").expect("valid script pattern"),
        script_ref: Regex::new(&format!(
            r"(?:python3?\s+)((?:{sd}/[\w\-]+/)?scripts/[\w.\-]+\.py)"
        ))
        .expect("valid script reference pattern"),
        plugin: surface.plugin_dir.as_ref().map(|dir| {
            Regex::new(&format!(r"{}/({NAME})\.ts", regex::escape(dir)))
                .expect("valid plugin pattern")
        }),
    });
    if let Ok(mut cache) = pattern_cache().lock() {
        cache.insert(key, compiled.clone());
    }
    compiled
}

/// Normalise a relative path, rejecting an escape before it is joined to a directory.
pub fn normalize_rel(rel: &str) -> Result<String> {
    let mut value = rel.trim().replace('\\', "/");
    if value.starts_with('/') || value.split('/').any(|part| part == "..") {
        return Err(HarnessError::Tree(format!(
            "path escapes the harness: {rel:?}"
        )));
    }
    while let Some(rest) = value.strip_prefix("./") {
        value = rest.to_string();
    }
    Ok(value.trim_matches('/').to_string())
}

/// Whether a path is on the editable surface. A predicate: it never fails.
pub fn is_allowed(surface: &SurfaceSpec, rel: &str) -> bool {
    let Ok(rel) = normalize_rel(rel) else {
        return false;
    };
    if surface.always_on.iter().any(|a| a == &rel) {
        return true;
    }
    if surface.hooks_file.as_deref() == Some(rel.as_str()) {
        return true;
    }
    let patterns = patterns(surface);
    if patterns.skill.is_match(&rel)
        || patterns.skill_script.is_match(&rel)
        || patterns.subagent.is_match(&rel)
        || patterns.script.is_match(&rel)
    {
        return true;
    }
    match &patterns.plugin {
        Some(plugin) => plugin.is_match(&rel),
        None => false,
    }
}

/// The skill names present in a tree.
pub fn skill_names(surface: &SurfaceSpec, tree: &HarnessTree) -> Vec<String> {
    let patterns = patterns(surface);
    let mut names: Vec<String> = tree
        .keys()
        .filter_map(|rel| {
            patterns
                .skill
                .captures(rel)
                .and_then(|caps| caps.get(1))
                .map(|name| name.as_str().to_string())
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The sub-agent names present in a tree.
pub fn subagent_names(surface: &SurfaceSpec, tree: &HarnessTree) -> Vec<String> {
    let patterns = patterns(surface);
    let mut names: Vec<String> = tree
        .keys()
        .filter_map(|rel| {
            patterns
                .subagent
                .captures(rel)
                .and_then(|caps| caps.get(1))
                .map(|name| name.as_str().to_string())
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Read every file on the editable surface from a directory.
///
/// Paths that exist on disk but are off the surface are collected into `rejected` when one is
/// supplied, so the proposer can be told which files were dropped.
pub fn read_tree(
    surface: &SurfaceSpec,
    dir: impl AsRef<Path>,
    mut rejected: Option<&mut Vec<String>>,
) -> HarnessTree {
    let dir = dir.as_ref();
    let mut out = HarnessTree::new();
    if !dir.is_dir() {
        return out;
    }
    let stubs = surface.stub_paths();
    for entry in walkdir::WalkDir::new(dir).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .components()
            .any(|component| component.as_os_str() == "__pycache__")
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(dir) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if stubs.contains(&rel) {
            continue;
        }
        if !is_allowed(surface, &rel) {
            if let Some(list) = rejected.as_mut() {
                list.push(rel);
            }
            continue;
        }
        out.insert(rel, read_text_lossy(path));
    }
    out
}

/// Read a file as UTF-8, replacing what cannot be decoded.
pub fn read_text_lossy(path: &Path) -> String {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// Whether a directory holds a harness tree: an always-on file is present.
pub fn is_tree(surface: &SurfaceSpec, dir: impl AsRef<Path>) -> bool {
    let dir = dir.as_ref();
    dir.is_dir() && surface.always_on.iter().any(|a| dir.join(a).is_file())
}

/// Materialise an exact editable tree, with the always-on files and the optional stubs present.
///
/// Files outside the editable surface are preserved; editable files already there are replaced.
pub fn write_tree(
    surface: &SurfaceSpec,
    tree: &HarnessTree,
    dest: impl AsRef<Path>,
    stubs: bool,
) -> Result<PathBuf> {
    let dest = dest.as_ref();
    std::fs::create_dir_all(dest)?;

    let stub_set = surface.stub_paths();
    for entry in walkdir::WalkDir::new(dest).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(dest) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if is_allowed(surface, &rel) || stub_set.contains(&rel) {
            let _ = std::fs::remove_file(entry.path());
        }
    }

    for always_on in &surface.always_on {
        let path = dest.join(always_on);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if !tree.contains_key(always_on) && !path.exists() {
            std::fs::write(&path, "")?;
        }
    }

    for (rel, content) in tree {
        let rel = normalize_rel(rel)?;
        let path = dest.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, content)?;
    }

    if stubs {
        for (rel, body) in &surface.stubs {
            let path = dest.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if !path.exists() {
                std::fs::write(&path, body)?;
            }
        }
    }
    Ok(dest.to_path_buf())
}

/// The concatenated always-on text.
pub fn always_on_text(surface: &SurfaceSpec, tree: &HarnessTree) -> String {
    surface
        .always_on
        .iter()
        .filter_map(|a| tree.get(a))
        .cloned()
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Give every skill a trigger line in the always-on text; return the names repaired.
///
/// A line that would push the body over the always-on cap is skipped instead.
pub fn autotrigger(surface: &SurfaceSpec, tree: &mut HarnessTree) -> Vec<String> {
    let cap = surface.always_on_max;
    let body = always_on_text(surface, tree);
    let mut fixed = Vec::new();
    for name in skill_names(surface, tree) {
        if body.contains(&name) {
            continue;
        }
        let front = tree
            .get(&format!("{}/{name}/SKILL.md", surface.skill_dir))
            .map(String::as_str)
            .unwrap_or("");
        let description = front
            .lines()
            .take(64)
            .find_map(|line| line.strip_prefix("description:"))
            .map(|value| value.trim().trim_end_matches('.').to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| format!("the {name} workflow applies"));
        let line = surface
            .trigger_line
            .replace("{name}", &name)
            .replace("{desc}", &description);
        if always_on_text(surface, tree).len() + line.len() + 2 > cap {
            continue;
        }
        let current = tree
            .get(&surface.autotrigger_file)
            .cloned()
            .unwrap_or_default();
        let updated = if current.trim().is_empty() {
            line.clone()
        } else {
            format!("{}\n{}", current.trim_end(), line)
        };
        tree.insert(surface.autotrigger_file.clone(), updated);
        fixed.push(name);
    }
    fixed
}

/// Validate the hooks file against the schema the framework dispatches.
///
/// A malformed hooks file never fires rather than erroring, so the shape is enforced where the
/// proposer sees it.
pub fn check_hooks(surface: &SurfaceSpec, src: &str, errs: &mut Vec<String>) {
    let Some(hooks_file) = surface.hooks_file.as_deref() else {
        return;
    };
    let document: serde_json::Value = match serde_json::from_str(src) {
        Ok(value) => value,
        Err(error) => {
            errs.push(format!("{hooks_file} is not valid JSON: {error}"));
            return;
        }
    };
    match surface.hook_schema {
        HookSchema::ClaudeCode => check_claude_code_hooks(surface, &document, errs),
        HookSchema::Phoenix => check_phoenix_hooks(surface, &document, errs),
    }
}

fn check_claude_code_hooks(
    surface: &SurfaceSpec,
    document: &serde_json::Value,
    errs: &mut Vec<String>,
) {
    let hooks_file = surface.hooks_file.clone().unwrap_or_default();
    let Some(hooks) = document.get("hooks").and_then(serde_json::Value::as_object) else {
        errs.push(format!(
            "{hooks_file} needs a top-level {{\"hooks\": {{\"<Event>\": [...]}}}} object"
        ));
        return;
    };
    if hooks.is_empty() {
        errs.push(format!(
            "{hooks_file} needs a top-level {{\"hooks\": {{\"<Event>\": [...]}}}} object"
        ));
        return;
    }
    for (event, entries) in hooks {
        if !surface.hook_events.iter().any(|known| known == event) {
            errs.push(format!(
                "{hooks_file}: unknown event {event:?}; the framework dispatches {} (PascalCase)",
                surface.hook_events.join(", ")
            ));
            continue;
        }
        let Some(entries) = entries.as_array() else {
            errs.push(format!(
                "{hooks_file}: {event} must map to a LIST of matcher entries"
            ));
            continue;
        };
        for (index, entry) in entries.iter().enumerate() {
            let Some(entry) = entry.as_object() else {
                errs.push(format!(
                    "{hooks_file}: {event}[{index}] needs a `hooks` list"
                ));
                continue;
            };
            let Some(hooks) = entry.get("hooks").and_then(serde_json::Value::as_array) else {
                errs.push(format!(
                    "{hooks_file}: {event}[{index}] needs a `hooks` list"
                ));
                continue;
            };
            for hook in hooks {
                let is_command =
                    hook.get("type").and_then(serde_json::Value::as_str) == Some("command");
                if !is_command {
                    errs.push(format!(
                        "{hooks_file}: {event}[{index}] hook type must be \"command\" - async/prompt/agent hooks are skipped as 'not supported yet'"
                    ));
                } else if hook
                    .get("command")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .is_none()
                {
                    errs.push(format!(
                        "{hooks_file}: {event}[{index}] has an empty `command`"
                    ));
                }
            }
        }
    }
}

fn check_phoenix_hooks(
    surface: &SurfaceSpec,
    document: &serde_json::Value,
    errs: &mut Vec<String>,
) {
    let hooks_file = surface.hooks_file.clone().unwrap_or_default();
    let Some(entries) = document.get("hooks").and_then(serde_json::Value::as_array) else {
        errs.push(format!(
            "{hooks_file} needs a top-level {{\"hooks\": [ ... ]}} list of Phoenix hook configurations"
        ));
        return;
    };
    for (index, entry) in entries.iter().enumerate() {
        match serde_json::from_value::<phoenix_hooks::HookConfig>(entry.clone()) {
            Ok(config) => {
                if !surface
                    .hook_events
                    .iter()
                    .any(|known| known == config.event.as_str())
                {
                    errs.push(format!(
                        "{hooks_file}: {index}: unknown event {:?}; the framework dispatches {}",
                        config.event.as_str(),
                        surface.hook_events.join(", ")
                    ));
                }
                if config.command.trim().is_empty() {
                    errs.push(format!("{hooks_file}: {index} has an empty `command`"));
                }
            }
            Err(error) => {
                errs.push(format!(
                    "{hooks_file}: {index} is not a Phoenix hook: {error}"
                ));
            }
        }
    }
}

/// Check that a Python helper parses.
///
/// The check needs a Python interpreter. When none is on the path the check is skipped rather
/// than failed: the tree is still valid, it just was not verified here.
pub fn check_python_syntax(rel: &str, src: &str) -> Option<String> {
    let interpreter = ["python3", "python", "py"].into_iter().find_map(|name| {
        std::process::Command::new(name)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()
            .filter(|status| status.success())
            .map(|_| name.to_string())
    })?;

    use std::io::Write;
    let mut child = std::process::Command::new(&interpreter)
        .arg("-c")
        .arg("import ast,sys;ast.parse(sys.stdin.read())")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    child.stdin.as_mut()?.write_all(src.as_bytes()).ok()?;
    let output = child.wait_with_output().ok()?;
    if output.status.success() {
        return None;
    }
    let detail = String::from_utf8_lossy(&output.stderr)
        .lines()
        .last()
        .unwrap_or("syntax error")
        .trim()
        .to_string();
    Some(format!(
        "{rel} does not compile: {detail}",
        detail = detail.chars().take(160).collect::<String>()
    ))
}

/// The census of a validated tree.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TreeCensus {
    /// The character count of the always-on text.
    pub always_on_chars: usize,
    /// The number of files on the surface.
    pub n_files: usize,
    /// The number of skills.
    pub skills: usize,
    /// The number of sub-agents.
    pub sub_agents: usize,
    /// The number of top-level scripts.
    pub scripts: usize,
    /// The number of plugins.
    pub plugins: usize,
    /// Whether the hooks file is present.
    pub hooks: usize,
}

/// The difference between two trees.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TreeDiff {
    /// Files only in the new tree.
    pub added: Vec<String>,
    /// Files only in the old tree.
    pub removed: Vec<String>,
    /// Files whose body changed.
    pub modified: Vec<String>,
    /// How many characters the always-on text grew (negative means it shrank).
    pub always_on_char_delta: isize,
}

impl TreeDiff {
    /// Whether the two trees are the same.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.modified.is_empty()
    }
}

/// How alike a set of candidate trees is. A collapse to one body is visible here.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diversity {
    /// How many trees were compared.
    pub n: usize,
    /// How many of them were byte-distinct.
    pub n_distinct: usize,
    /// The mean pairwise line-Jaccard similarity.
    pub mean_line_jaccard: f64,
}

/// Validate a tree. Every problem is collected, so one round trip reports them all.
pub fn validate(
    surface: &SurfaceSpec,
    tree: &HarnessTree,
    allow_subagents: bool,
    always_on_max: Option<usize>,
    reserved_scripts: &[String],
) -> Result<TreeCensus> {
    let mut errs: Vec<String> = Vec::new();
    let patterns = patterns(surface);
    let cap = always_on_max.unwrap_or(surface.always_on_max);
    let body = always_on_text(surface, tree);

    if body.len() > cap {
        errs.push(format!(
            "always-on content is {} chars, over the {cap} cap; {}",
            body.len(),
            surface.always_on_cap_reason
        ));
    }
    if surface.reject_empty_always_on && body.trim().is_empty() {
        errs.push(format!(
            "{} is empty - it is the only always-on file on this framework, so an empty one is a harness that does not exist",
            surface.always_on.first().cloned().unwrap_or_default()
        ));
    }

    let skills = check_skills(surface, tree, &body, &mut errs);
    let sub_agents = check_subagents(surface, tree, allow_subagents, &mut errs);

    for (rel, src) in tree {
        let is_script = patterns.script.is_match(rel);
        let is_skill_script = surface.compile_skill_scripts
            && patterns.skill_script.is_match(rel)
            && rel.ends_with(".py");
        if is_script || is_skill_script {
            if let Some(problem) = check_python_syntax(rel, src) {
                errs.push(problem);
            }
        }
    }

    if let Some(hooks_file) = surface.hooks_file.as_deref() {
        if let Some(src) = tree.get(hooks_file) {
            check_hooks(surface, src, &mut errs);
        }
    }

    check_script_references(surface, tree, &patterns, reserved_scripts, &mut errs);

    if !errs.is_empty() {
        return Err(HarnessError::Tree(errs.join(" | ")));
    }

    Ok(TreeCensus {
        always_on_chars: body.len(),
        n_files: tree.len(),
        skills: skills.len(),
        sub_agents: sub_agents.len(),
        scripts: tree
            .keys()
            .filter(|rel| patterns.script.is_match(rel))
            .count(),
        plugins: tree
            .keys()
            .filter(|rel| {
                patterns
                    .plugin
                    .as_ref()
                    .map(|plugin| plugin.is_match(rel))
                    .unwrap_or(false)
            })
            .count(),
        hooks: surface
            .hooks_file
            .as_ref()
            .map(|file| usize::from(tree.contains_key(file)))
            .unwrap_or(0),
    })
}

fn check_skills(
    surface: &SurfaceSpec,
    tree: &HarnessTree,
    body: &str,
    errs: &mut Vec<String>,
) -> Vec<String> {
    let skills = skill_names(surface, tree);
    for name in &skills {
        let rel = format!("{}/{name}/SKILL.md", surface.skill_dir);
        let front = tree.get(&rel).map(String::as_str).unwrap_or("");
        let head: String = front.chars().take(600).collect();
        if !head
            .lines()
            .any(|line| line.starts_with("description:") && line[12..].trim().len() > 0)
        {
            errs.push(format!(
                "{rel} needs a `description:` in its frontmatter, or the skill is dropped SILENTLY at load"
            ));
        }
        let declared = head.lines().find_map(|line| {
            line.strip_prefix("name:")
                .map(|value| value.trim().to_string())
        });
        match surface.skill_name_rule {
            SkillNameRule::MustMatch => {
                if declared.as_deref() != Some(name.as_str()) {
                    errs.push(format!(
                        "{rel} needs frontmatter `name: {name}` matching its directory (a mismatch is dropped SILENTLY at load)"
                    ));
                }
            }
            SkillNameRule::OverridesDir => {
                if let Some(declared) = declared {
                    if declared != *name {
                        errs.push(format!(
                            "{rel} frontmatter `name: {declared}` OVERRIDES the directory name at load, so every trigger line naming `{name}` stops matching; drop the `name:` line or make it `name: {name}`"
                        ));
                    }
                }
            }
        }
        if !body.contains(name.as_str()) {
            errs.push(format!(
                "skill '{name}' is never named in the always-on text, so the agent will not know to invoke it - an untriggered skill is dead weight. {}",
                surface.trigger_hint.replace("{name}", name)
            ));
        }
    }
    skills
}

fn check_subagents(
    surface: &SurfaceSpec,
    tree: &HarnessTree,
    allow_subagents: bool,
    errs: &mut Vec<String>,
) -> Vec<String> {
    let subagents = subagent_names(surface, tree);
    if !subagents.is_empty() && !allow_subagents {
        errs.push(format!(
            "sub_agents are not available on this deployment: {}",
            subagents.join(", ")
        ));
    }
    for name in &subagents {
        let rel = format!("sub_agents/{name}/AGENT.md");
        let front = tree.get(&rel).map(String::as_str).unwrap_or("");
        let head: String = front.chars().take(600).collect();
        if surface.subagent_requires_mode
            && !head.lines().any(|line| line.trim() == "mode: subagent")
        {
            errs.push(format!("{rel} needs frontmatter `mode: subagent`"));
        }
        if !head
            .lines()
            .any(|line| line.starts_with("description:") && line[12..].trim().len() > 0)
        {
            errs.push(format!("{rel} needs a `description:`"));
        }
    }
    subagents
}

fn check_script_references(
    surface: &SurfaceSpec,
    tree: &HarnessTree,
    patterns: &Patterns,
    reserved_scripts: &[String],
    errs: &mut Vec<String>,
) {
    let have: std::collections::BTreeSet<&str> = tree
        .keys()
        .filter(|rel| patterns.script.is_match(rel) || patterns.skill_script.is_match(rel))
        .map(String::as_str)
        .collect();
    for (rel, src) in tree {
        let mentions_script =
            patterns.skill.is_match(rel) || surface.always_on.iter().any(|a| a == rel);
        if !mentions_script {
            continue;
        }
        for captures in patterns.script_ref.captures_iter(src) {
            let Some(reference) = captures.get(1) else {
                continue;
            };
            let reference = reference.as_str();
            let basename = reference.rsplit('/').next().unwrap_or(reference);
            if reserved_scripts.iter().any(|reserved| reserved == basename) {
                continue;
            }
            if !have.contains(reference) {
                errs.push(format!(
                    "{rel} invokes `{reference}` but that file is not in the harness"
                ));
            }
        }
    }
}

/// Summarise the difference between two trees.
pub fn diff_summary(surface: &SurfaceSpec, before: &HarnessTree, after: &HarnessTree) -> TreeDiff {
    let added: Vec<String> = after
        .keys()
        .filter(|rel| !before.contains_key(*rel))
        .cloned()
        .collect();
    let removed: Vec<String> = before
        .keys()
        .filter(|rel| !after.contains_key(*rel))
        .cloned()
        .collect();
    let modified: Vec<String> = after
        .iter()
        .filter(|(rel, body)| before.get(*rel).map(|old| old != *body).unwrap_or(false))
        .map(|(rel, _)| rel.clone())
        .collect();
    TreeDiff {
        added,
        removed,
        modified,
        always_on_char_delta: always_on_text(surface, after).len() as isize
            - always_on_text(surface, before).len() as isize,
    }
}

/// Pairwise line-Jaccard over candidate trees, so a collapse to one body is visible.
pub fn diversity(trees: &BTreeMap<String, HarnessTree>) -> Diversity {
    let names: Vec<&String> = trees.keys().collect();
    if names.len() < 2 {
        return Diversity {
            n: names.len(),
            n_distinct: names.len(),
            mean_line_jaccard: 1.0,
        };
    }
    let lines = |tree: &HarnessTree| -> std::collections::BTreeSet<String> {
        tree.iter()
            .flat_map(|(rel, body)| {
                body.lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(move |line| format!("{rel}:{line}"))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let sets: BTreeMap<&String, std::collections::BTreeSet<String>> = names
        .iter()
        .map(|name| (*name, lines(&trees[*name])))
        .collect();
    let mut similarities = Vec::new();
    for (index, left) in names.iter().enumerate() {
        for right in names.iter().skip(index + 1) {
            let left_set = &sets[left];
            let right_set = &sets[right];
            let union = left_set.union(right_set).count();
            let intersection = left_set.intersection(right_set).count();
            similarities.push(if union == 0 {
                1.0
            } else {
                intersection as f64 / union as f64
            });
        }
    }
    let distinct = names
        .iter()
        .map(|name| trees[*name].clone())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let mean = if similarities.is_empty() {
        1.0
    } else {
        round4(similarities.iter().sum::<f64>() / similarities.len() as f64)
    };
    Diversity {
        n: names.len(),
        n_distinct: distinct,
        mean_line_jaccard: mean,
    }
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::phoenix_surface;

    fn tree_of(pairs: &[(&str, &str)]) -> HarnessTree {
        pairs
            .iter()
            .map(|(rel, body)| (rel.to_string(), body.to_string()))
            .collect()
    }

    #[test]
    fn normalise_rejects_escapes() {
        assert!(normalize_rel("skills/a/SKILL.md").is_ok());
        assert!(normalize_rel("../etc/passwd").is_err());
        assert!(normalize_rel("/etc/passwd").is_err());
        assert_eq!(
            normalize_rel("./skills/a/SKILL.md").unwrap(),
            "skills/a/SKILL.md"
        );
    }

    #[test]
    fn the_surface_accepts_its_own_components() {
        let surface = phoenix_surface();
        assert!(is_allowed(&surface, "systemprompt.md"));
        assert!(is_allowed(&surface, "skills/doc_review/SKILL.md"));
        assert!(is_allowed(&surface, "skills/doc_review/scripts/check.py"));
        assert!(is_allowed(&surface, "sub_agents/reviewer/AGENT.md"));
        assert!(is_allowed(&surface, "scripts/check_totals.py"));
        assert!(!is_allowed(&surface, "README.md"));
        assert!(!is_allowed(&surface, "skills/Bad Name/SKILL.md"));
    }

    #[test]
    fn an_untriggered_skill_is_rejected() {
        let surface = phoenix_surface();
        let tree = tree_of(&[
            ("systemprompt.md", "You are Phoenix."),
            (
                "skills/doc_review/SKILL.md",
                "---\nname: doc_review\ndescription: Review a doc\n---\nBody",
            ),
        ]);
        let error = validate(&surface, &tree, true, None, &[]).unwrap_err();
        assert!(error
            .to_string()
            .contains("never named in the always-on text"));
    }

    #[test]
    fn a_named_skill_validates() {
        let surface = phoenix_surface();
        let tree = tree_of(&[
            (
                "systemprompt.md",
                "You are Phoenix. When reviewing, load the `doc_review` skill.",
            ),
            (
                "skills/doc_review/SKILL.md",
                "---\nname: doc_review\ndescription: Review a document\n---\nBody",
            ),
        ]);
        let census = validate(&surface, &tree, true, None, &[]).unwrap();
        assert_eq!(census.skills, 1);
        assert_eq!(census.n_files, 2);
    }

    #[test]
    fn a_missing_script_is_rejected() {
        let surface = phoenix_surface();
        let tree = tree_of(&[("systemprompt.md", "Run `python3 scripts/check_totals.py`.")]);
        let error = validate(&surface, &tree, true, None, &[]).unwrap_err();
        assert!(error.to_string().contains("is not in the harness"));
    }

    #[test]
    fn autotrigger_adds_a_narrow_line() {
        let surface = phoenix_surface();
        let mut tree = tree_of(&[
            ("systemprompt.md", "You are Phoenix."),
            (
                "skills/doc_review/SKILL.md",
                "---\nname: doc_review\ndescription: Review a document.\n---\nBody",
            ),
        ]);
        let fixed = autotrigger(&surface, &mut tree);
        assert_eq!(fixed, vec!["doc_review".to_string()]);
        assert!(tree["guardrails.md"].contains("doc_review"));
    }

    #[test]
    fn the_diff_summarises_the_change() {
        let surface = phoenix_surface();
        let before = tree_of(&[("systemprompt.md", "a")]);
        let after = tree_of(&[("systemprompt.md", "ab"), ("skills/x/SKILL.md", "x")]);
        let diff = diff_summary(&surface, &before, &after);
        assert_eq!(diff.added, vec!["skills/x/SKILL.md".to_string()]);
        assert_eq!(diff.modified, vec!["systemprompt.md".to_string()]);
        assert_eq!(diff.always_on_char_delta, 1);
    }

    #[test]
    fn diversity_sees_a_collapse() {
        let surface = phoenix_surface();
        let one = tree_of(&[("systemprompt.md", "same")]);
        let two = tree_of(&[("systemprompt.md", "same")]);
        let three = tree_of(&[("systemprompt.md", "different")]);
        let trees = BTreeMap::from([
            ("a".to_string(), one.clone()),
            ("b".to_string(), two),
            ("c".to_string(), three),
        ]);
        let report = diversity(&trees);
        assert_eq!(report.n, 3);
        assert_eq!(report.n_distinct, 2);
        assert!(report.mean_line_jaccard < 1.0);
        let _ = surface;
    }
}
