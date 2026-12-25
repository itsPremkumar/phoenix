use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

pub const STORAGE_PROVIDER: &str = "phoenix-storage-surrealdb";

#[must_use]
pub fn baselines_dir() -> std::path::PathBuf {
    // Kept inside the crate so the baseline files travel with the library that
    // reads them. They used to live in config/arch-baselines, which was deleted
    // by 705a221 while the crate was already gone.
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("baselines")
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DependencySpec {
    #[serde(default)]
    pub package: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub workspace: bool,
    #[serde(default, rename = "default-features")]
    pub default_features: Option<bool>,
    #[serde(default)]
    pub optional: bool,
}

impl DependencySpec {
    #[must_use]
    pub fn package_name(&self, key: &str) -> String {
        self.package.clone().unwrap_or_else(|| key.to_string())
    }

    #[must_use]
    pub fn keeps_default_features(&self, workspace_default_features: Option<bool>) -> bool {
        self.default_features.unwrap_or_else(|| {
            if self.workspace {
                workspace_default_features.unwrap_or(true)
            } else {
                true
            }
        })
    }
}

/// The dependency sections of one crate manifest.
///
/// Only `[dependencies]`, `[dev-dependencies]` and `[build-dependencies]` are
/// captured. Target-specific sections such as
/// `[target.'cfg(unix)'.dependencies]` are intentionally out of scope: a gate
/// that reasons about the portable graph must not silently change its verdict
/// with the host target. A gate that needs them must model them explicitly.
#[derive(Debug, Clone, Default)]
pub struct MemberManifest {
    pub package: String,
    pub dependencies: BTreeMap<String, DependencySpec>,
    pub dev_dependencies: BTreeMap<String, DependencySpec>,
    pub build_dependencies: BTreeMap<String, DependencySpec>,
}

impl MemberManifest {
    #[must_use]
    pub fn all_dependencies(&self) -> Vec<(DependencySection, String, DependencySpec)> {
        let mut all = Vec::new();
        for (section, deps) in [
            (DependencySection::Normal, &self.dependencies),
            (DependencySection::Dev, &self.dev_dependencies),
            (DependencySection::Build, &self.build_dependencies),
        ] {
            for (key, spec) in deps {
                all.push((section, key.clone(), spec.clone()));
            }
        }
        all
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencySection {
    Normal,
    Dev,
    Build,
}

#[derive(Debug, thiserror::Error)]
pub enum GateError {
    #[error("could not read {0}: {1}")]
    Io(String, String),
    #[error("could not parse {0}: {1}")]
    Parse(String, String),
}

/// # Errors
///
/// Returns an error when the manifest TOML is invalid.
pub fn parse_manifest(contents: &str, label: &str) -> Result<MemberManifest, GateError> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        package: Option<Package>,
        #[serde(default)]
        dependencies: BTreeMap<String, RawDependency>,
        #[serde(default, rename = "dev-dependencies")]
        dev_dependencies: BTreeMap<String, RawDependency>,
        #[serde(default, rename = "build-dependencies")]
        build_dependencies: BTreeMap<String, RawDependency>,
    }
    #[derive(Deserialize)]
    struct Package {
        name: String,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawDependency {
        Simple(String),
        Detailed(DependencySpec),
    }

    let raw: Raw = toml::from_str(contents)
        .map_err(|error| GateError::Parse(label.to_string(), error.to_string()))?;
    let collect = |entries: BTreeMap<String, RawDependency>| -> BTreeMap<String, DependencySpec> {
        entries
            .into_iter()
            .map(|(key, dependency)| {
                let spec = match dependency {
                    RawDependency::Simple(version) => DependencySpec {
                        version: Some(version),
                        ..DependencySpec::default()
                    },
                    RawDependency::Detailed(spec) => spec,
                };
                (key, spec)
            })
            .collect()
    };
    Ok(MemberManifest {
        package: raw.package.map(|package| package.name).unwrap_or_default(),
        dependencies: collect(raw.dependencies),
        dev_dependencies: collect(raw.dev_dependencies),
        build_dependencies: collect(raw.build_dependencies),
    })
}

/// # Errors
///
/// Returns an error when the manifest cannot be read or parsed.
pub fn load_manifest(path: &Path) -> Result<MemberManifest, GateError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| GateError::Io(path.display().to_string(), error.to_string()))?;
    parse_manifest(&contents, &path.display().to_string())
}

#[derive(Debug, Clone)]
pub struct Member {
    pub package: String,
    pub path: String,
    pub manifest: MemberManifest,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDependency {
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub default_features: Option<bool>,
    /// The real package name when `[workspace.dependencies]` renames one
    /// (`boa = { package = "boa_engine", ... }`). A member inheriting the
    /// dependency as `boa.workspace = true` then carries no `package` of its
    /// own, so the rename is only visible here.
    #[serde(default)]
    pub package: Option<String>,
}

#[must_use]
pub fn tree_crates(repo_root: &Path) -> Vec<Member> {
    let mut crates = Vec::new();
    for path in crates_in_the_tree(repo_root) {
        let manifest_path = repo_root.join(&path).join("Cargo.toml");
        let Ok(manifest) = load_manifest(&manifest_path) else {
            continue;
        };
        crates.push(Member {
            package: manifest.package.clone(),
            path,
            manifest,
        });
    }
    crates
}

/// # Errors
///
/// Returns an error when the workspace manifest cannot be read or parsed.
pub fn workspace_members(workspace_manifest: &Path) -> Result<Vec<Member>, GateError> {
    #[derive(Deserialize, Default)]
    struct Raw {
        #[serde(default)]
        workspace: RawWorkspace,
    }
    #[derive(Deserialize, Default)]
    struct RawWorkspace {
        #[serde(default)]
        members: Vec<String>,
    }

    let contents = std::fs::read_to_string(workspace_manifest).map_err(|error| {
        GateError::Io(workspace_manifest.display().to_string(), error.to_string())
    })?;
    let raw: Raw = toml::from_str(&contents).map_err(|error| {
        GateError::Parse(workspace_manifest.display().to_string(), error.to_string())
    })?;
    let root = workspace_manifest
        .parent()
        .unwrap_or_else(|| Path::new("."));
    let mut members = Vec::new();
    for path in raw.workspace.members {
        let manifest_path = root.join(&path).join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let manifest = load_manifest(&manifest_path)?;
        members.push(Member {
            package: manifest.package.clone(),
            path: path.replace('\\', "/"),
            manifest,
        });
    }
    Ok(members)
}

/// # Errors
///
/// Returns an error when the workspace manifest cannot be read or parsed.
pub fn workspace_dependencies(
    workspace_manifest: &Path,
) -> Result<BTreeMap<String, WorkspaceDependency>, GateError> {
    #[derive(Deserialize, Default)]
    struct Raw {
        #[serde(default)]
        workspace: RawWorkspace,
    }
    #[derive(Deserialize, Default)]
    struct RawWorkspace {
        #[serde(default)]
        dependencies: BTreeMap<String, RawDependency>,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawDependency {
        Simple(String),
        Detailed {
            #[serde(default)]
            version: Option<String>,
            #[serde(default, rename = "default-features")]
            default_features: Option<bool>,
            #[serde(default)]
            package: Option<String>,
        },
    }

    let contents = std::fs::read_to_string(workspace_manifest).map_err(|error| {
        GateError::Io(workspace_manifest.display().to_string(), error.to_string())
    })?;
    let raw: Raw = toml::from_str(&contents).map_err(|error| {
        GateError::Parse(workspace_manifest.display().to_string(), error.to_string())
    })?;
    let mut dependencies = BTreeMap::new();
    for (key, dependency) in raw.workspace.dependencies {
        let entry = match dependency {
            RawDependency::Simple(version) => WorkspaceDependency {
                version: Some(version),
                default_features: None,
                package: None,
            },
            RawDependency::Detailed {
                version,
                default_features,
                package,
            } => WorkspaceDependency {
                version,
                default_features,
                package,
            },
        };
        dependencies.insert(key, entry);
    }
    Ok(dependencies)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineDepBaseline {
    #[serde(default)]
    pub crates: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineDepViolation {
    pub crate_name: String,
}

impl std::fmt::Display for EngineDepViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} depends on {} without `default-features = false`",
            self.crate_name, STORAGE_PROVIDER
        )
    }
}

#[must_use]
pub fn engine_dep_crates(
    members: &[Member],
    workspace: &BTreeMap<String, WorkspaceDependency>,
) -> BTreeSet<String> {
    let workspace_default = workspace
        .get(STORAGE_PROVIDER)
        .and_then(|entry| entry.default_features);
    let mut crates = BTreeSet::new();
    for member in members {
        for (_, key, spec) in member.manifest.all_dependencies() {
            if spec.package_name(&key) != STORAGE_PROVIDER {
                continue;
            }
            if spec.keeps_default_features(workspace_default) {
                crates.insert(member.package.clone());
                break;
            }
        }
    }
    crates
}

#[must_use]
pub fn engine_dep_findings(
    baseline: &EngineDepBaseline,
    current: &BTreeSet<String>,
) -> Vec<EngineDepViolation> {
    current
        .iter()
        .filter(|crate_name| !baseline.crates.contains(*crate_name))
        .map(|crate_name| EngineDepViolation {
            crate_name: crate_name.clone(),
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurrealFilesBaseline {
    #[serde(default)]
    pub files: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SurrealFileViolation {
    pub crate_name: String,
    pub file: String,
}

impl std::fmt::Display for SurrealFileViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} touches Surreal in {} and is not in the G3 baseline",
            self.crate_name, self.file
        )
    }
}

#[must_use]
pub fn surreal_patterns() -> Vec<Regex> {
    [
        r"\.query\(",
        r"(?:^|[^_A-Za-z0-9])surrealdb::",
        r"DEFINE TABLE",
        r"RELATE ",
    ]
    .iter()
    .filter_map(|pattern| Regex::new(pattern).ok())
    .collect()
}

#[must_use]
pub fn file_touches_surreal(contents: &str, patterns: &[Regex]) -> bool {
    contents
        .lines()
        .any(|line| patterns.iter().any(|pattern| pattern.is_match(line)))
}

pub fn surreal_files(repo_root: &Path, members: &[Member]) -> BTreeMap<String, BTreeSet<String>> {
    let patterns = surreal_patterns();
    let mut files: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for member in members {
        if member.package == STORAGE_PROVIDER {
            continue;
        }
        let root = repo_root.join(&member.path);
        for entry in walkdir::WalkDir::new(&root)
            .into_iter()
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                continue;
            }
            if path
                .components()
                .any(|component| component.as_os_str() == "target")
            {
                continue;
            }
            let Ok(contents) = std::fs::read_to_string(path) else {
                continue;
            };
            if file_touches_surreal(&contents, &patterns) {
                let relative = path
                    .strip_prefix(&root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/");
                files
                    .entry(member.package.clone())
                    .or_default()
                    .insert(relative);
            }
        }
    }
    files
}

#[must_use]
pub fn surreal_file_findings(
    baseline: &SurrealFilesBaseline,
    current: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<SurrealFileViolation> {
    let mut found = Vec::new();
    for (crate_name, files) in current {
        let recorded = baseline.files.get(crate_name);
        for file in files {
            let known = recorded.is_some_and(|recorded| recorded.contains(file));
            if !known {
                found.push(SurrealFileViolation {
                    crate_name: crate_name.clone(),
                    file: file.clone(),
                });
            }
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnusedDepsBaseline {
    #[serde(default)]
    pub unused: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnusedDepViolation {
    pub crate_name: String,
    pub dependency: String,
}

impl std::fmt::Display for UnusedDepViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} declares {} but no source uses it",
            self.crate_name, self.dependency
        )
    }
}

#[must_use]
pub fn lib_name(crate_name: &str) -> String {
    crate_name.replace('-', "_")
}

#[must_use]
pub fn source_uses_crate(contents: &str, lib: &str) -> bool {
    let path_use = format!("{lib}::");
    let root_use = format!("use {lib};");
    let alias_use = format!("use {lib} as ");
    contents.contains(&path_use) || contents.contains(&root_use) || contents.contains(&alias_use)
}

fn file_in_dependency_scope(relative_path: &str, section: DependencySection) -> bool {
    let is_crate_root_source = !relative_path.contains('/') && relative_path != "build.rs";
    match section {
        DependencySection::Normal => relative_path.starts_with("src/") || is_crate_root_source,
        DependencySection::Dev => {
            relative_path.starts_with("src/")
                || is_crate_root_source
                || relative_path.starts_with("tests/")
                || relative_path.starts_with("benches/")
                || relative_path.starts_with("examples/")
        }
        DependencySection::Build => relative_path == "build.rs",
    }
}

fn is_not_nested_crate(entry: &walkdir::DirEntry) -> bool {
    entry.depth() == 0 || !entry.file_type().is_dir() || !entry.path().join("Cargo.toml").is_file()
}

pub fn unused_workspace_deps(
    repo_root: &Path,
    members: &[Member],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut unused: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for member in members {
        for (section, key, spec) in member.manifest.all_dependencies() {
            let name = spec.package_name(&key);
            if !name.starts_with("phoenix-") {
                continue;
            }
            if unused
                .entry(member.package.clone())
                .or_default()
                .contains(&name)
            {
                continue;
            }
            let lib = lib_name(&name);
            let member_root = repo_root.join(&member.path);
            let mut used = false;
            for entry in walkdir::WalkDir::new(&member_root)
                .into_iter()
                .filter_entry(is_not_nested_crate)
                .filter_map(Result::ok)
            {
                let path = entry.path();
                if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                    continue;
                }
                if path
                    .components()
                    .any(|component| component.as_os_str() == "target")
                {
                    continue;
                }
                let relative = path
                    .strip_prefix(&member_root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if !file_in_dependency_scope(&relative, section) {
                    continue;
                }
                let Ok(contents) = std::fs::read_to_string(path) else {
                    continue;
                };
                if source_uses_crate(&contents, &lib) {
                    used = true;
                    break;
                }
            }
            if !used {
                unused
                    .entry(member.package.clone())
                    .or_default()
                    .insert(name);
            }
        }
    }
    unused
}

#[must_use]
pub fn unused_dep_findings(
    baseline: &UnusedDepsBaseline,
    current: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<UnusedDepViolation> {
    let mut found = Vec::new();
    for (crate_name, deps) in current {
        let recorded = baseline.unused.get(crate_name);
        for dependency in deps {
            let known = recorded.is_some_and(|recorded| recorded.contains(dependency));
            if !known {
                found.push(UnusedDepViolation {
                    crate_name: crate_name.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurrealVersionsBaseline {
    #[serde(default)]
    pub requirements: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SurrealVersionViolation {
    pub requirement: String,
    pub crate_name: String,
}

impl std::fmt::Display for SurrealVersionViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} declares surrealdb {:?}, which the workspace does not pin",
            self.crate_name, self.requirement
        )
    }
}

#[must_use]
pub fn surrealdb_requirements(
    members: &[Member],
    workspace: &BTreeMap<String, WorkspaceDependency>,
) -> BTreeMap<String, BTreeSet<String>> {
    let workspace_requirement = workspace
        .get("surrealdb")
        .and_then(|entry| entry.version.clone())
        .unwrap_or_else(|| "unpinned".to_string());
    let mut requirements: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    requirements
        .entry(workspace_requirement.clone())
        .or_default()
        .insert("workspace".to_string());
    for member in members {
        for (_, key, spec) in member.manifest.all_dependencies() {
            if spec.package_name(&key) != "surrealdb" {
                continue;
            }
            let requirement = if spec.workspace {
                workspace_requirement.clone()
            } else {
                spec.version
                    .clone()
                    .unwrap_or_else(|| "unpinned".to_string())
            };
            requirements
                .entry(requirement)
                .or_default()
                .insert(member.package.clone());
        }
    }
    requirements
}

#[must_use]
pub fn surreal_version_findings(
    baseline: &SurrealVersionsBaseline,
    current: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<SurrealVersionViolation> {
    let mut found = Vec::new();
    for (requirement, crates) in current {
        let recorded = baseline.requirements.get(requirement);
        for crate_name in crates {
            let known = recorded.is_some_and(|recorded| recorded.contains(crate_name));
            if !known {
                found.push(SurrealVersionViolation {
                    requirement: requirement.clone(),
                    crate_name: crate_name.clone(),
                });
            }
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompatCountBaseline {
    #[serde(default)]
    pub count: u64,
}

pub fn count_compat_shims(compat_dir: &Path) -> u64 {
    let count = walkdir::WalkDir::new(compat_dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_dir())
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .filter(|entry| {
            !entry
                .path()
                .components()
                .any(|component| component.as_os_str() == "target")
        })
        .count();
    u64::try_from(count).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatCountViolation {
    pub baseline: u64,
    pub current: u64,
}

impl std::fmt::Display for CompatCountViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the compat shim count grew from {} to {}",
            self.baseline, self.current
        )
    }
}

#[must_use]
pub fn compat_count_finding(
    baseline: &CompatCountBaseline,
    current: u64,
) -> Option<CompatCountViolation> {
    if current > baseline.count {
        Some(CompatCountViolation {
            baseline: baseline.count,
            current,
        })
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Concern {
    pub name: &'static str,
    pub owner: &'static str,
    pub markers: &'static [&'static str],
}

pub const CONCERNS: &[Concern] = &[
    Concern {
        name: "provider wire formats",
        owner: "phoenix-provider-formats",
        markers: &[
            "format_messages",
            "format_tools",
            "convert_messages",
            "convert_tools",
        ],
    },
    Concern {
        name: "agent wire vocabulary",
        owner: "phoenix-agent-types",
        markers: &[
            "ThinkingLevel",
            "StopReason",
            "AssistantContent",
            "ToolResultMessage",
            "ProviderResponse",
        ],
    },
    Concern {
        name: "terminal theme",
        owner: "phoenix-tui",
        markers: &[
            "UiTheme",
            "ThemeId",
            "ThemeMode",
            "adapt_color_for_theme",
            "ThemeColor",
            "ThemeBg",
        ],
    },
    Concern {
        name: "browser control",
        owner: "phoenix-browser",
        markers: &["BrowserConfig", "MAX_SCREENSHOT_BYTES", "PageInfo"],
    },
    Concern {
        name: "html to text",
        owner: "phoenix-web",
        markers: &["html_to_text", "html_to_markdown"],
    },
    Concern {
        name: "web search",
        owner: "phoenix-web",
        markers: &["SearchProvider", "SearchEngine", "SearchBackend"],
    },
    Concern {
        name: "embedding trait",
        owner: "phoenix-models",
        markers: &["Embedder"],
    },
    Concern {
        name: "deterministic embedder",
        owner: "phoenix-storage-contracts",
        markers: &["HashingEmbedding", "HashingEmbedder"],
    },
    Concern {
        name: "rank fusion",
        owner: "phoenix-memory-service",
        markers: &["RRF_K", "rrf_fuse", "rrf_score", "reciprocal_rank_fusion"],
    },
    Concern {
        name: "conversation compaction",
        owner: "phoenix-agent",
        markers: &["prune_tool_results", "deterministic_summary"],
    },
    Concern {
        name: "bot profile",
        owner: "phoenix-bot",
        markers: &[
            "BotProfile",
            "CapabilityScope",
            "BotRoutine",
            "BotPerformance",
            "BotHealthRow",
            "KillSwitchState",
            "BotInbox",
            "InboxMessage",
            "ProfileRevision",
            "ProfileProposal",
            "RollbackRequest",
            "BotBehaviorMode",
            "BotFocusMode",
            "BotDirectory",
        ],
    },
    Concern {
        name: "kanban board",
        owner: "phoenix-kanban",
        markers: &[
            "KanbanCard",
            "KanbanBoard",
            "KanbanColumn",
            "CardStatus",
            "CardPriority",
        ],
    },
    Concern {
        name: "message thread",
        owner: "phoenix-messages",
        markers: &["ChatMessage", "GroupRoom", "DmThread", "RoomMode"],
    },
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConcernBaseline {
    #[serde(default)]
    pub owners: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConcernViolation {
    pub concern: String,
    pub crate_name: String,
    pub reason: String,
}

impl std::fmt::Display for ConcernViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the concern `{}` now has {} `{}`",
            self.concern, self.reason, self.crate_name
        )
    }
}

fn marker_pattern(marker: &str) -> Option<Regex> {
    Regex::new(&format!(
        r"\b(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:async\s+)?(?:unsafe\s+)?(?:fn|struct|enum|trait|type|union|const)\s+{}\b",
        regex::escape(marker)
    ))
    .ok()
}

pub fn concern_owners(
    root: &Path,
    members: &[Member],
) -> BTreeMap<String, BTreeMap<String, BTreeSet<String>>> {
    let mut owners: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for concern in CONCERNS {
        let patterns = concern
            .markers
            .iter()
            .filter_map(|marker| marker_pattern(marker))
            .collect::<Vec<_>>();
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for member in members {
            let member_root = root.join(&member.path);
            for entry in walkdir::WalkDir::new(&member_root)
                .into_iter()
                .filter_entry(is_not_nested_crate)
                .filter_map(Result::ok)
            {
                let path = entry.path();
                if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                    continue;
                }
                if path.components().any(|component| {
                    let name = component.as_os_str();
                    name == "target" || name == "vendor"
                }) {
                    continue;
                }
                let Ok(contents) = std::fs::read_to_string(path) else {
                    continue;
                };
                if !patterns.iter().any(|pattern| pattern.is_match(&contents)) {
                    continue;
                }
                let relative = path
                    .strip_prefix(&member_root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/");
                found
                    .entry(member.package.clone())
                    .or_default()
                    .insert(relative);
            }
        }
        owners.insert(concern.name.to_string(), found);
    }
    owners
}

#[must_use]
pub fn concern_findings(
    baseline: &ConcernBaseline,
    current: &BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
) -> Vec<ConcernViolation> {
    let mut found = Vec::new();
    for concern in CONCERNS {
        let crates = current.get(concern.name).cloned().unwrap_or_default();
        let recorded = baseline.owners.get(concern.name);
        for (crate_name, files) in &crates {
            let known_files = recorded
                .and_then(|owners| owners.get(crate_name))
                .cloned()
                .unwrap_or_default();
            if known_files.is_empty() {
                found.push(ConcernViolation {
                    concern: concern.name.to_string(),
                    crate_name: crate_name.clone(),
                    reason: "a second owner".to_string(),
                });
                continue;
            }
            if crate_name == concern.owner {
                continue;
            }
            for file in files {
                if !known_files.contains(file) {
                    found.push(ConcernViolation {
                        concern: concern.name.to_string(),
                        crate_name: crate_name.clone(),
                        reason: format!("a second copy in {file}"),
                    });
                }
            }
        }
        if !crates.contains_key(concern.owner) {
            found.push(ConcernViolation {
                concern: concern.name.to_string(),
                crate_name: concern.owner.to_string(),
                reason: "no longer owns".to_string(),
            });
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreachableCrateBaseline {
    #[serde(default)]
    pub crates: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnreachableCrateViolation {
    pub crate_name: String,
}

impl std::fmt::Display for UnreachableCrateViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the crate `{}` has no consumer; wire it up or delete it",
            self.crate_name
        )
    }
}

#[must_use]
pub fn unreachable_crates(members: &[Member]) -> BTreeSet<String> {
    let mut depended_on: BTreeSet<String> = BTreeSet::new();
    for member in members {
        for (_, key, spec) in member.manifest.all_dependencies() {
            let name = spec.package_name(&key);
            if name.starts_with("phoenix-") {
                depended_on.insert(name);
            }
        }
    }
    members
        .iter()
        .filter(|member| !depended_on.contains(&member.package))
        .map(|member| member.package.clone())
        .collect()
}

#[must_use]
pub fn unreachable_crate_findings(
    baseline: &UnreachableCrateBaseline,
    current: &BTreeSet<String>,
) -> Vec<UnreachableCrateViolation> {
    let mut found = Vec::new();
    for crate_name in current {
        if !baseline.crates.contains(crate_name) {
            found.push(UnreachableCrateViolation {
                crate_name: crate_name.clone(),
            });
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnwiredDeclaration {
    pub name: String,
    pub reason: String,
    pub detail: String,
}

pub const UNWIRED_MANIFEST: &str = "unwired-crates.toml";

/// # Errors
///
/// Returns an error when the unwired-crate manifest cannot be read or parsed.
pub fn declared_unwired(manifest_path: &Path) -> Result<Vec<UnwiredDeclaration>, GateError> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        crates: Vec<RawCrate>,
    }
    #[derive(Deserialize)]
    struct RawCrate {
        name: String,
        #[serde(default)]
        reason: String,
        #[serde(default)]
        detail: String,
    }
    let contents = std::fs::read_to_string(manifest_path)
        .map_err(|error| GateError::Io(manifest_path.display().to_string(), error.to_string()))?;
    let raw: Raw = toml::from_str(&contents).map_err(|error| {
        GateError::Parse(manifest_path.display().to_string(), error.to_string())
    })?;
    Ok(raw
        .crates
        .into_iter()
        .map(|entry| UnwiredDeclaration {
            name: entry.name,
            reason: entry.reason,
            detail: entry.detail,
        })
        .collect())
}

#[must_use]
pub fn undeclared_unwired_findings(
    current: &BTreeSet<String>,
    declared: &[UnwiredDeclaration],
) -> Vec<UnreachableCrateViolation> {
    let mut found = Vec::new();
    for crate_name in current {
        if !declared.iter().any(|entry| &entry.name == crate_name) {
            found.push(UnreachableCrateViolation {
                crate_name: crate_name.clone(),
            });
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShimTarget {
    pub shim: String,
    pub target_crate: String,
    pub module: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnresolvedShim {
    pub shim: String,
    pub target: String,
}

impl std::fmt::Display for UnresolvedShim {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the compat shim `{}` re-exports `{}`, which is not there",
            self.shim, self.target
        )
    }
}

pub fn compat_shim_targets(repo_root: &Path, members: &[Member]) -> Vec<ShimTarget> {
    let compat = repo_root.join("crates").join("compat");
    let Ok(shim_pattern) = Regex::new(r"pub\s+use\s+([a-z0-9_]+)(?:::([a-z0-9_]+))?\s*::\*;")
    else {
        return Vec::new();
    };
    let mut targets = Vec::new();
    for entry in walkdir::WalkDir::new(&compat)
        .into_iter()
        .filter_map(Result::ok)
    {
        let manifest = entry.path().join("Cargo.toml");
        let lib = entry.path().join("src").join("lib.rs");
        if !manifest.is_file() || !lib.is_file() {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&lib) else {
            continue;
        };
        let Some(name) = member_package_name(&manifest) else {
            continue;
        };
        for found in shim_pattern.captures_iter(&contents) {
            targets.push(ShimTarget {
                shim: name.clone(),
                target_crate: found
                    .get(1)
                    .map(|value| value.as_str().to_string())
                    .unwrap_or_default(),
                module: found.get(2).map(|value| value.as_str().to_string()),
            });
        }
    }
    let _ = members;
    targets.sort();
    targets
}

fn member_package_name(manifest: &Path) -> Option<String> {
    let contents = std::fs::read_to_string(manifest).ok()?;
    Regex::new(r#"(?m)^name\s*=\s*"([^"]+)""#)
        .ok()?
        .captures(&contents)
        .and_then(|found| found.get(1).map(|value| value.as_str().to_string()))
}

#[must_use]
pub fn unresolved_shim_findings(repo_root: &Path, members: &[Member]) -> Vec<UnresolvedShim> {
    let mut found = Vec::new();
    for target in compat_shim_targets(repo_root, members) {
        let Some(member) = members
            .iter()
            .find(|member| member.package == target.target_crate)
        else {
            continue;
        };
        let root = repo_root.join(&member.path).join("src");
        let Some(module) = target.module.as_deref() else {
            if !root.join("lib.rs").is_file() {
                found.push(UnresolvedShim {
                    shim: target.shim.clone(),
                    target: target.target_crate.clone(),
                });
            }
            continue;
        };
        let as_file = root.join(format!("{module}.rs"));
        let as_dir = root.join(module).join("mod.rs");
        if as_file.is_file() || as_dir.is_file() {
            continue;
        }
        let Ok(root_contents) = std::fs::read_to_string(root.join("lib.rs")) else {
            found.push(UnresolvedShim {
                shim: target.shim.clone(),
                target: format!("{}::{}", target.target_crate, module),
            });
            continue;
        };
        let declared = Regex::new(&format!(r"(?m)^\s*pub\s+mod\s+{module}\b"))
            .is_ok_and(|pattern| pattern.is_match(&root_contents));
        if !declared {
            found.push(UnresolvedShim {
                shim: target.shim.clone(),
                target: format!("{}::{}", target.target_crate, module),
            });
        }
    }
    found.sort();
    found
}

pub const OWNERS_MANIFEST: &str = "crates/OWNERS.toml";

pub const CRATE_ROLES: &[&str] = &[
    "contract", "engine", "surface", "bundle", "toolkit", "root", "zone",
];

pub const CRATE_STATUSES: &[&str] = &["live", "wired", "wired-pending", "parked", "planned"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateDeclaration {
    pub name: String,
    pub path: String,
    pub role: String,
    pub status: String,
    pub concern: String,
    pub owner: String,
    pub shadows: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CrateDeclarationViolation {
    pub crate_name: String,
    pub reason: String,
}

impl std::fmt::Display for CrateDeclarationViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the crate `{}` is not declared correctly: {}",
            self.crate_name, self.reason
        )
    }
}

/// # Errors
///
/// Returns an error when the ownership manifest cannot be read or parsed.
pub fn declared_crates(manifest_path: &Path) -> Result<Vec<CrateDeclaration>, GateError> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        crates: Vec<RawCrate>,
    }
    #[derive(Deserialize)]
    struct RawCrate {
        #[serde(default)]
        name: String,
        #[serde(default)]
        path: String,
        #[serde(default)]
        role: String,
        #[serde(default)]
        status: String,
        #[serde(default)]
        concern: String,
        #[serde(default)]
        owner: String,
        #[serde(default)]
        shadows: Vec<String>,
        #[serde(default)]
        reason: Option<String>,
    }
    let contents = std::fs::read_to_string(manifest_path)
        .map_err(|error| GateError::Io(manifest_path.display().to_string(), error.to_string()))?;
    let raw: Raw = toml::from_str(&contents).map_err(|error| {
        GateError::Parse(manifest_path.display().to_string(), error.to_string())
    })?;
    Ok(raw
        .crates
        .into_iter()
        .map(|entry| CrateDeclaration {
            name: entry.name,
            path: entry.path,
            role: entry.role,
            status: entry.status,
            concern: entry.concern,
            owner: entry.owner,
            shadows: entry.shadows,
            reason: entry.reason,
        })
        .collect())
}

pub fn crates_in_the_tree(repo_root: &Path) -> Vec<String> {
    let crates = repo_root.join("crates");
    let mut found = Vec::new();
    for entry in walkdir::WalkDir::new(&crates)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_dir() {
            continue;
        }
        let path = entry.path();
        if path.components().any(|component| {
            let name = component.as_os_str();
            name == "target" || name == "vendor"
        }) {
            continue;
        }
        if !path.join("Cargo.toml").is_file() {
            continue;
        }
        let relative = path
            .strip_prefix(repo_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        found.push(relative);
    }
    found.sort();
    found
}

pub fn crate_declaration_findings(
    repo_root: &Path,
    declared: &[CrateDeclaration],
) -> Vec<CrateDeclarationViolation> {
    let mut found = Vec::new();
    let paths = crates_in_the_tree(repo_root);

    for path in &paths {
        let entry = declared.iter().find(|entry| &entry.path == path);
        let Some(entry) = entry else {
            found.push(CrateDeclarationViolation {
                crate_name: path.clone(),
                reason: "it has no row in the owners manifest".to_string(),
            });
            continue;
        };
        if entry.name.trim().is_empty() {
            found.push(CrateDeclarationViolation {
                crate_name: path.clone(),
                reason: "it declares no name".to_string(),
            });
        }
        if !CRATE_ROLES.contains(&entry.role.as_str()) {
            found.push(CrateDeclarationViolation {
                crate_name: entry.name.clone(),
                reason: format!("its role `{}` is not one of the known roles", entry.role),
            });
        }
        if !CRATE_STATUSES.contains(&entry.status.as_str()) {
            found.push(CrateDeclarationViolation {
                crate_name: entry.name.clone(),
                reason: format!(
                    "its status `{}` is not one of the known states",
                    entry.status
                ),
            });
        }
        if entry.concern.trim().is_empty() {
            found.push(CrateDeclarationViolation {
                crate_name: entry.name.clone(),
                reason: "it declares no concern".to_string(),
            });
        }
        if entry.owner.trim().is_empty() {
            found.push(CrateDeclarationViolation {
                crate_name: entry.name.clone(),
                reason: "it declares no owner".to_string(),
            });
        }
        if entry.status == "parked" && entry.reason.as_deref().is_none_or(str::is_empty) {
            found.push(CrateDeclarationViolation {
                crate_name: entry.name.clone(),
                reason: "it is parked but gives no reason".to_string(),
            });
        }
    }

    for entry in declared {
        if !paths.iter().any(|path| path == &entry.path) {
            found.push(CrateDeclarationViolation {
                crate_name: entry.name.clone(),
                reason: format!("it declares `{}`, which is not in the tree", entry.path),
            });
        }
    }

    found.sort();
    found
}

#[must_use]
pub fn shadow_description_findings(
    repo_root: &Path,
    declared: &[CrateDeclaration],
) -> Vec<CrateDeclarationViolation> {
    let description_pattern = Regex::new(r#"(?m)^description\s*=\s*"([^"]*)""#).ok();
    let mut found = Vec::new();
    for entry in declared {
        if entry.shadows.is_empty() || entry.owner == entry.name {
            continue;
        }
        let manifest = repo_root.join(&entry.path).join("Cargo.toml");
        let Ok(contents) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let description = description_pattern
            .as_ref()
            .and_then(|pattern| pattern.captures(&contents))
            .and_then(|found| found.get(1).map(|value| value.as_str().to_string()))
            .unwrap_or_default();
        if !description.contains(&entry.owner) {
            found.push(CrateDeclarationViolation {
                crate_name: entry.name.clone(),
                reason: format!(
                    "it shadows `{}` but its description does not name the owner",
                    entry.owner
                ),
            });
        }
    }
    found.sort();
    found
}

pub const VOCABULARY_MANIFEST: &str = "crates/kernel/phoenix-arch-tests/shared-vocabulary.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VocabularyDecision {
    pub name: String,
    pub decision: String,
    pub owner: Option<String>,
    pub concern: Option<String>,
    pub crates: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VocabularyViolation {
    pub name: String,
    pub reason: String,
}

impl std::fmt::Display for VocabularyViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the shared name `{}` is not decided correctly: {}",
            self.name, self.reason
        )
    }
}

/// # Errors
///
/// Returns an error when the shared-vocabulary manifest cannot be read or
/// parsed.
pub fn vocabulary_decisions(manifest_path: &Path) -> Result<Vec<VocabularyDecision>, GateError> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        names: Vec<RawName>,
    }
    #[derive(Deserialize)]
    struct RawName {
        #[serde(default)]
        name: String,
        #[serde(default)]
        decision: String,
        #[serde(default)]
        owner: Option<String>,
        #[serde(default)]
        concern: Option<String>,
        #[serde(default)]
        crates: Vec<String>,
    }
    let contents = std::fs::read_to_string(manifest_path)
        .map_err(|error| GateError::Io(manifest_path.display().to_string(), error.to_string()))?;
    let raw: Raw = toml::from_str(&contents).map_err(|error| {
        GateError::Parse(manifest_path.display().to_string(), error.to_string())
    })?;
    Ok(raw
        .names
        .into_iter()
        .map(|entry| VocabularyDecision {
            name: entry.name,
            decision: entry.decision,
            owner: entry.owner,
            concern: entry.concern,
            crates: entry.crates,
        })
        .collect())
}

pub fn declared_type_names(repo_root: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let Ok(pattern) = Regex::new(
        r"(?m)^\s*pub(?:\([^)]*\))?\s+(?:struct|enum|trait|union)\s+([A-Z][A-Za-z0-9_]*)",
    ) else {
        return BTreeMap::new();
    };
    let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for member in tree_crates(repo_root) {
        let member_root = repo_root.join(&member.path);
        for entry in walkdir::WalkDir::new(&member_root)
            .into_iter()
            .filter_entry(is_not_nested_crate)
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                continue;
            }
            if path.components().any(|component| {
                let name = component.as_os_str();
                name == "target" || name == "vendor"
            }) {
                continue;
            }
            let Ok(contents) = std::fs::read_to_string(path) else {
                continue;
            };
            for found in pattern.captures_iter(&contents) {
                let Some(name) = found.get(1).map(|value| value.as_str().to_string()) else {
                    continue;
                };
                declared
                    .entry(name)
                    .or_default()
                    .insert(member.package.clone());
            }
        }
    }
    declared
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabularyBaseline {
    #[serde(default)]
    pub names: BTreeSet<String>,
}

#[must_use]
pub fn vocabulary_findings(
    repo_root: &Path,
    decisions: &[VocabularyDecision],
) -> Vec<VocabularyViolation> {
    let declared = declared_type_names(repo_root);
    let mut found = Vec::new();

    let decided = decisions
        .iter()
        .map(|decision| decision.name.as_str())
        .collect::<BTreeSet<_>>();

    for (name, crates) in &declared {
        if crates.len() < 2 {
            continue;
        }
        if !decided.contains(name.as_str()) {
            found.push(VocabularyViolation {
                name: name.clone(),
                reason: "it is declared by more than one crate and nobody decided about it"
                    .to_string(),
            });
        }
    }

    for decision in decisions {
        let Some(crates) = declared.get(&decision.name) else {
            continue;
        };
        if crates.len() < 2 {
            continue;
        }
        match decision.decision.as_str() {
            "same" => {
                let Some(owner) = decision.owner.as_deref() else {
                    found.push(VocabularyViolation {
                        name: decision.name.clone(),
                        reason: "it is decided `same` but names no owner".to_string(),
                    });
                    continue;
                };
                let others = decision
                    .crates
                    .iter()
                    .filter(|crate_name| crate_name.as_str() != owner)
                    .filter(|crate_name| crates.contains(crate_name.as_str()))
                    .cloned()
                    .collect::<Vec<_>>();
                if !others.is_empty() {
                    found.push(VocabularyViolation {
                        name: decision.name.clone(),
                        reason: format!(
                            "it is owned by `{owner}` but {} still declare{} it",
                            others.join(", "),
                            if others.len() == 1 { "s" } else { "" }
                        ),
                    });
                }
            }
            "boundary" | "different" => {}
            other => found.push(VocabularyViolation {
                name: decision.name.clone(),
                reason: format!("its decision `{other}` is not one of the known decisions"),
            }),
        }
    }

    found.sort();
    found
}

#[must_use]
pub fn vocabulary_new_findings(
    baseline: &VocabularyBaseline,
    current: &[VocabularyViolation],
) -> Vec<VocabularyViolation> {
    current
        .iter()
        .filter(|finding| !baseline.names.contains(&finding.name))
        .cloned()
        .collect()
}

pub const BOT_VOCABULARY: &[(&str, &str)] = &[
    ("BotState", "phoenix-core"),
    ("BotPatch", "phoenix-core"),
    ("BotProfile", "phoenix-bot"),
    ("BotProfileRepository", "phoenix-bot"),
    ("CapabilityScope", "phoenix-bot"),
    ("DeclaredScope", "phoenix-bot"),
    ("KnownCapability", "phoenix-bot"),
    ("BotRoutine", "phoenix-bot"),
    ("BotPerformance", "phoenix-bot"),
    ("BotUsage", "phoenix-bot"),
    ("BotHealthRow", "phoenix-bot"),
    ("HealthSummary", "phoenix-bot"),
    ("FleetHealthOverview", "phoenix-bot"),
    ("KillSwitchState", "phoenix-bot"),
    ("BotInbox", "phoenix-bot"),
    ("InboxMessage", "phoenix-bot"),
    ("BotChatSummary", "phoenix-bot"),
    ("ProfileRevision", "phoenix-bot"),
    ("ProfileProposal", "phoenix-bot"),
    ("RollbackRequest", "phoenix-bot"),
    ("BotDirectory", "phoenix-bot"),
    ("BotFocusMode", "phoenix-bot"),
    ("BotFocusModeRegistry", "phoenix-bot"),
    ("NewBot", "phoenix-bot"),
    ("BotEvent", "phoenix-bot"),
    ("BotModelConfig", "phoenix-bot"),
    ("BotSummary", "phoenix-bot"),
    ("BotMemoryScope", "phoenix-bot"),
    ("BotSkillBinding", "phoenix-bot"),
    ("BotToolBinding", "phoenix-bot"),
    ("ResolvedBotModel", "phoenix-bot"),
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotVocabularyViolation {
    pub name: String,
    pub reason: String,
}

impl std::fmt::Display for BotVocabularyViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the bot name `{}` has more than one owner: {}",
            self.name, self.reason
        )
    }
}

#[must_use]
pub fn bot_vocabulary_findings(repo_root: &Path) -> Vec<BotVocabularyViolation> {
    let declared = declared_type_names(repo_root);
    let mut found = Vec::new();
    for (name, owner) in BOT_VOCABULARY {
        let Some(crates) = declared.get(*name) else {
            continue;
        };
        let others = crates
            .iter()
            .filter(|crate_name| crate_name.as_str() != *owner)
            .cloned()
            .collect::<Vec<_>>();
        if !others.is_empty() {
            found.push(BotVocabularyViolation {
                name: (*name).to_string(),
                reason: format!(
                    "`{}` owns it, but {} also declare{} it",
                    owner,
                    others.join(", "),
                    if others.len() == 1 { "s" } else { "" }
                ),
            });
        }
    }
    found.sort();
    found
}

pub const FABRICATED_BOT_FACTS: &[(&str, &str)] = &[
    (
        r"reputation_score:\s*100",
        "a perfect reputation for every bot",
    ),
    (r#"reputation_tier:\s*"gold""#, "a gold tier for every bot"),
    (
        r"success_rate_percent:\s*100\.0",
        "a perfect success rate for every bot",
    ),
    (r"kill_switch:\s*false", "a kill switch that is always off"),
    (r"stale:\s*0,", "a fleet with no stale bots"),
    (r"dead:\s*0,", "a fleet with no dead bots"),
];

fn bot_crate_files(repo_root: &Path) -> Vec<(String, String)> {
    let root = repo_root
        .join("crates")
        .join("plugins")
        .join("work")
        .join("phoenix-bot");
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(&root)
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("rs") {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(path) else {
            continue;
        };
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        files.push((relative, contents));
    }
    files
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotFactViolation {
    pub file: String,
    pub reason: String,
}

impl std::fmt::Display for BotFactViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the bot crate states {} in {}",
            self.reason, self.file
        )
    }
}

#[must_use]
pub fn bot_fact_findings(repo_root: &Path) -> Vec<BotFactViolation> {
    let mut found = Vec::new();
    for (file, contents) in bot_crate_files(repo_root) {
        for (pattern, reason) in FABRICATED_BOT_FACTS {
            let Ok(regex) = Regex::new(pattern) else {
                continue;
            };
            if regex.is_match(&contents) {
                found.push(BotFactViolation {
                    file: file.clone(),
                    reason: (*reason).to_string(),
                });
            }
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotReachabilityViolation {
    pub name: String,
    pub file: String,
}

impl std::fmt::Display for BotReachabilityViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the bot crate publishes `{}` and nothing uses it ({})",
            self.name, self.file
        )
    }
}

#[must_use]
pub fn bot_public_symbols(repo_root: &Path) -> Vec<(String, String)> {
    let Ok(pattern) = Regex::new(
        r"(?m)^\s*pub\s+(?:async\s+)?(?:fn|struct|enum|trait|const|static|type)\s+([A-Za-z_][A-Za-z0-9_]*)",
    ) else {
        return Vec::new();
    };
    let mut symbols = Vec::new();
    for (file, contents) in bot_crate_files(repo_root) {
        for found in pattern.captures_iter(&contents) {
            let Some(name) = found.get(1).map(|value| value.as_str().to_string()) else {
                continue;
            };
            symbols.push((name, file.clone()));
        }
    }
    symbols.sort();
    symbols.dedup();
    symbols
}

pub fn bot_reachability_findings(repo_root: &Path) -> Vec<BotReachabilityViolation> {
    let symbols = bot_public_symbols(repo_root);
    if symbols.is_empty() {
        return Vec::new();
    }
    let mut files: Vec<(String, String)> = Vec::new();
    for entry in walkdir::WalkDir::new(repo_root.join("crates"))
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("rs") {
            continue;
        }
        if path.components().any(|component| {
            let name = component.as_os_str();
            name == "target" || name == "vendor"
        }) {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(path) else {
            continue;
        };
        let relative = path
            .strip_prefix(repo_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        files.push((relative, contents));
    }
    let mut found = Vec::new();
    for (name, declaring_file) in symbols {
        let declaring = format!("crates/plugins/work/phoenix-bot/{declaring_file}");
        let reached = files
            .iter()
            .filter(|(file, _)| file.as_str() != declaring)
            .any(|(_, contents)| contents.contains(&name));
        if reached {
            continue;
        }
        found.push(BotReachabilityViolation {
            name,
            file: declaring_file,
        });
    }
    found.sort();
    found
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotReachabilityBaseline {
    #[serde(default)]
    pub names: BTreeSet<String>,
}

#[must_use]
pub fn bot_reachability_new_findings(
    baseline: &BotReachabilityBaseline,
    current: &[BotReachabilityViolation],
) -> Vec<BotReachabilityViolation> {
    current
        .iter()
        .filter(|finding| !baseline.names.contains(&finding.name))
        .cloned()
        .collect()
}

pub const BOT_CAPABILITY_ROUTES: &[(&str, &str)] = &[
    ("bot.profile", "/{id}"),
    ("bot.capabilities", "/{id}/capabilities"),
    ("bot.performance", "/{id}/performance"),
    ("bot.inbox", "/{id}/inbox"),
    ("bot.routines", "/{id}/routines"),
    ("bot.health", "/health/overview"),
    ("bot.kill_switch", "/kill-switch"),
    ("bot.audit", "/{id}/events"),
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotCapabilityViolation {
    pub capability: String,
    pub reason: String,
}

impl std::fmt::Display for BotCapabilityViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the bot plugin advertises `{}` but {}",
            self.capability, self.reason
        )
    }
}

#[must_use]
pub fn bot_capability_findings(repo_root: &Path) -> Vec<BotCapabilityViolation> {
    let router = repo_root
        .join("crates")
        .join("plugins")
        .join("work")
        .join("phoenix-bot")
        .join("src")
        .join("api")
        .join("router.rs");
    let Ok(contents) = std::fs::read_to_string(&router) else {
        return vec![BotCapabilityViolation {
            capability: "bot.profile".to_string(),
            reason: "the bot router cannot be read".to_string(),
        }];
    };
    let mut found = Vec::new();
    for (capability, route) in BOT_CAPABILITY_ROUTES {
        if !contents.contains(&format!("\"{route}\"")) {
            found.push(BotCapabilityViolation {
                capability: (*capability).to_string(),
                reason: format!("no route serves it (`{route}` is missing)"),
            });
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct OwnerLabelViolation {
    pub file: String,
    pub reason: String,
}

impl std::fmt::Display for OwnerLabelViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the owner label in {} is written as a literal: {}",
            self.file, self.reason
        )
    }
}

pub fn owner_label_findings(repo_root: &Path) -> Vec<OwnerLabelViolation> {
    let Ok(literal) =
        Regex::new(r#"(?:open_isolated|store_for_owner|scoped_to)\(\s*"(local(?:-user)?)""#)
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in walkdir::WalkDir::new(repo_root.join("crates"))
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("rs") {
            continue;
        }
        if path.components().any(|component| {
            let name = component.as_os_str();
            name == "target" || name == "vendor"
        }) {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(path) else {
            continue;
        };
        for found_literal in literal.captures_iter(&contents) {
            let Some(label) = found_literal.get(1).map(|value| value.as_str()) else {
                continue;
            };
            let relative = path
                .strip_prefix(repo_root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            found.push(OwnerLabelViolation {
                file: relative,
                reason: format!(
                    "`{label}` is written as a literal; use LOCAL_OWNER_SCOPE, or a named \
                     constant for a label that is deliberately not the local one"
                ),
            });
        }
    }
    found.sort();
    found
}

/// The schema manifest is now the version-controlled migration directory,
/// not a Rust source file. Reading the `.surql` files keeps the gate working
/// when the legacy DDL literals are eventually removed from `schema/mod.rs`.
pub const SCHEMA_MANIFEST: &str = "crates/platform/storage/phoenix-storage-schema/migrations";

pub const CONCERN_STORES: &[(&str, &str, &[&str])] = &[
    ("kanban board", "task", &["board_id"]),
    (
        "project directory",
        "phoenix_project",
        &["company_id", "folder"],
    ),
    ("message thread", "agent_message", &["group_id", "to_bot"]),
];

pub const CONCERN_VOCABULARIES: &[(&str, &[&str])] = &[
    ("kanban board", &["backlog", "inprogress", "review", "done"]),
    ("bot profile", &["active", "sleeping", "archived"]),
];

fn schema_field(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("DEFINE FIELD IF NOT EXISTS ")?;
    let (field, rest) = rest.split_once(" ON TABLE ")?;
    let (table, _) = rest.split_once(' ')?;
    Some((table.to_string(), field.to_string()))
}

fn collect_schema_fields(contents: &str, tables: &mut BTreeMap<String, BTreeSet<String>>) {
    for line in contents.lines() {
        if let Some((table, field)) = schema_field(line) {
            tables.entry(table).or_default().insert(field);
        }
    }
}

/// Parse the schema manifest into `table -> fields`.
///
/// `path` is normally the `crates/platform/storage/phoenix-storage-schema/migrations`
/// directory; all `*.surql` files
/// in it are read in filename order. A single file path is still accepted so
/// the helper can be pointed at a legacy Rust schema source during the
/// transition.
pub fn schema_tables(path: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut tables: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    if path.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else {
            return tables;
        };
        let mut files: Vec<std::path::PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|file| file.extension().and_then(|value| value.to_str()) == Some("surql"))
            .collect();
        files.sort();
        for file in files {
            if let Ok(contents) = std::fs::read_to_string(file) {
                collect_schema_fields(&contents, &mut tables);
            }
        }
    } else if let Ok(contents) = std::fs::read_to_string(path) {
        collect_schema_fields(&contents, &mut tables);
    } else {
        // A path that is neither a directory nor readable contributes nothing.
    }
    tables
}

fn state_key(raw: &str) -> String {
    raw.chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(char::to_lowercase)
        .collect()
}

fn strip_attributes(part: &str) -> String {
    let mut cleaned = String::new();
    let mut rest = part;
    while let Some(found) = rest.find("#[") {
        cleaned.push_str(&rest[..found]);
        rest = &rest[found + 2..];
        let Some(close) = rest.find(']') else {
            break;
        };
        rest = &rest[close + 1..];
    }
    cleaned.push_str(rest);
    cleaned
}

fn enum_variants(body: &str) -> BTreeSet<String> {
    let mut variants = BTreeSet::new();
    for part in body.split(',') {
        let cleaned = strip_attributes(part);
        let name = cleaned
            .trim()
            .split([' ', '{', '(', ':'])
            .next()
            .unwrap_or_default();
        if !name.is_empty() && name.chars().all(char::is_alphanumeric) {
            variants.insert(state_key(name));
        }
    }
    variants
}

pub fn enum_vocabulary(root: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut enums: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for member in tree_crates(root) {
        let member_root = root.join(&member.path);
        for entry in walkdir::WalkDir::new(&member_root)
            .into_iter()
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                continue;
            }
            let Ok(contents) = std::fs::read_to_string(path) else {
                continue;
            };
            let mut cursor = 0;
            while let Some(found) = contents[cursor..].find("enum ") {
                let start = cursor + found;
                let Some(open) = contents[start..].find('{') else {
                    break;
                };
                let open = start + open;
                let Some(close) = contents[open..].find('}') else {
                    break;
                };
                let name = contents[start + 5..open]
                    .trim()
                    .split([' ', ':', '<', '('])
                    .next()
                    .unwrap_or_default()
                    .to_string();
                if !name.is_empty() {
                    enums.insert(name, enum_variants(&contents[open + 1..open + close]));
                }
                cursor = open + close + 1;
                if cursor >= contents.len() {
                    break;
                }
            }
        }
    }
    enums
}

#[must_use]
pub fn concern_store_findings(repo_root: &Path) -> Vec<String> {
    let tables = schema_tables(&repo_root.join(SCHEMA_MANIFEST));
    let mut found = Vec::new();
    for (concern, canonical, markers) in CONCERN_STORES {
        for (table, fields) in &tables {
            if table == canonical {
                continue;
            }
            if markers.iter().all(|marker| fields.contains(*marker)) {
                found.push(format!(
                    "the concern `{concern}` is also stored in the table `{table}`"
                ));
            }
        }
    }
    found.sort();
    found
}

#[must_use]
pub fn concern_vocabulary_findings(repo_root: &Path) -> Vec<String> {
    let enums = enum_vocabulary(repo_root);
    let mut found = Vec::new();
    for (concern, markers) in CONCERN_VOCABULARIES {
        let holders = enums
            .iter()
            .filter(|(_, variants)| markers.iter().all(|marker| variants.contains(*marker)))
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        if holders.len() > 1 {
            found.push(format!(
                "the concern `{concern}` has {} state vocabularies: {}",
                holders.len(),
                holders.join(", ")
            ));
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreBaseline {
    #[serde(default)]
    pub findings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabularyOfStoresBaseline {
    #[serde(default)]
    pub findings: Vec<String>,
}

#[must_use]
pub fn concern_store_new_findings(baseline: &StoreBaseline, current: &[String]) -> Vec<String> {
    current
        .iter()
        .filter(|finding| !baseline.findings.contains(finding))
        .cloned()
        .collect()
}

#[must_use]
pub fn concern_vocabulary_new_findings(
    baseline: &VocabularyOfStoresBaseline,
    current: &[String],
) -> Vec<String> {
    current
        .iter()
        .filter(|finding| !baseline.findings.contains(finding))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_parses_in_every_dependency_shape() {
        let manifest = parse_manifest(
            "\
[package]
name = \"phoenix-sample\"

[dependencies]
phoenix-core.workspace = true
phoenix-events = { workspace = true, optional = true }
serde = \"1\"

[dev-dependencies]
phoenix-tools.workspace = true
",
            "test",
        )
        .unwrap();
        assert_eq!(manifest.package, "phoenix-sample");
        assert_eq!(manifest.dependencies.len(), 3);
        let events = &manifest.dependencies["phoenix-events"];
        assert!(events.workspace);
        assert!(events.optional);
        assert_eq!(manifest.dependencies["serde"].version.as_deref(), Some("1"));
        assert!(manifest.dev_dependencies.contains_key("phoenix-tools"));
        assert!(manifest.build_dependencies.is_empty());
    }

    #[test]
    fn a_renamed_dependency_reports_its_real_name() {
        let manifest = parse_manifest(
            "\
[package]
name = \"phoenix-sample\"

[dependencies]
aliased = { package = \"phoenix-core\", workspace = true }
",
            "test",
        )
        .unwrap();
        let spec = &manifest.dependencies["aliased"];
        assert_eq!(spec.package_name("aliased"), "phoenix-core");
    }

    #[test]
    fn a_workspace_dependency_rename_keeps_its_package_name() {
        let directory = tempfile::TempDir::new().unwrap();
        let manifest = directory.path().join("Cargo.toml");
        std::fs::write(
            &manifest,
            "\
[workspace.dependencies]
boa = { package = \"boa_engine\", path = \"vendor/boa\" }
plain = { path = \"vendor/plain\" }
",
        )
        .unwrap();
        let workspace = workspace_dependencies(&manifest).unwrap();
        assert_eq!(workspace["boa"].package.as_deref(), Some("boa_engine"));
        assert_eq!(workspace["plain"].package, None);
    }

    #[test]
    fn default_features_default_to_kept_unless_overridden() {
        let workspace_entry = WorkspaceDependency {
            version: Some("=4.0.0".to_string()),
            default_features: Some(false),
            package: None,
        };
        let inherited = DependencySpec {
            workspace: true,
            ..DependencySpec::default()
        };
        assert!(!inherited.keeps_default_features(workspace_entry.default_features));
        let overridden = DependencySpec {
            workspace: true,
            default_features: Some(true),
            ..DependencySpec::default()
        };
        assert!(overridden.keeps_default_features(Some(false)));
        let direct = DependencySpec {
            version: Some("1".to_string()),
            ..DependencySpec::default()
        };
        assert!(direct.keeps_default_features(None));
    }

    #[test]
    fn a_path_reference_counts_as_usage() {
        assert!(source_uses_crate(
            "fn main() { phoenix_events::publish(); }",
            "phoenix_events"
        ));
    }

    #[test]
    fn a_use_statement_counts_as_usage() {
        assert!(source_uses_crate(
            "use phoenix_events::Event;\nfn main() {}",
            "phoenix_events"
        ));
    }

    #[test]
    fn a_prose_mention_does_not_count_as_usage() {
        assert!(!source_uses_crate(
            "//! Publishes through `phoenix-events`.",
            "phoenix_events"
        ));
    }

    #[test]
    fn a_partial_name_does_not_count_as_usage() {
        assert!(!source_uses_crate(
            "use phoenix_events_extra::Thing;",
            "phoenix_events"
        ));
    }

    #[test]
    fn dependency_scope_separates_src_from_tests() {
        assert!(file_in_dependency_scope(
            "src/lib.rs",
            DependencySection::Normal
        ));
        assert!(!file_in_dependency_scope(
            "tests/gates.rs",
            DependencySection::Normal
        ));
        assert!(file_in_dependency_scope(
            "tests/gates.rs",
            DependencySection::Dev
        ));
        assert!(file_in_dependency_scope(
            "src/lib.rs",
            DependencySection::Dev
        ));
        assert!(file_in_dependency_scope(
            "build.rs",
            DependencySection::Build
        ));
        assert!(!file_in_dependency_scope(
            "src/lib.rs",
            DependencySection::Build
        ));
    }

    #[test]
    fn the_marker_fields_name_exactly_one_table_per_concern() {
        let tables = schema_tables(&crate::repo_root().join(SCHEMA_MANIFEST));
        for (concern, canonical, markers) in CONCERN_STORES {
            let holders = tables
                .iter()
                .filter(|(_, fields)| markers.iter().all(|marker| fields.contains(*marker)))
                .map(|(table, _)| table.as_str())
                .collect::<Vec<_>>();
            assert!(
                holders.len() == 1 && holders[0] == *canonical,
                "the concern `{concern}` lives in {holders:?}, expected only `{canonical}`"
            );
        }
    }

    #[test]
    fn the_state_names_name_exactly_one_enum_per_concern() {
        let enums = enum_vocabulary(&crate::repo_root());
        for (concern, markers) in CONCERN_VOCABULARIES {
            let matches = enums
                .iter()
                .filter(|(_, variants)| markers.iter().all(|marker| variants.contains(*marker)))
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>();
            assert!(
                matches.len() == 1,
                "the concern `{concern}` has {} vocabularies: {matches:?}",
                matches.len()
            );
        }
    }

    fn workspace_with_storage(
        default_features: Option<bool>,
    ) -> BTreeMap<String, WorkspaceDependency> {
        BTreeMap::from([(
            STORAGE_PROVIDER.to_string(),
            WorkspaceDependency {
                version: None,
                default_features,
                package: None,
            },
        )])
    }

    #[test]
    fn an_engine_dep_without_default_features_off_is_a_violation() {
        let manifest = parse_manifest(
            "\
[package]
name = \"phoenix-plugin\"

[dependencies]
phoenix-storage-surrealdb.workspace = true
",
            "test",
        )
        .unwrap();
        let members = vec![Member {
            package: manifest.package.clone(),
            path: "crates/x/phoenix-plugin".to_string(),
            manifest,
        }];
        let current = engine_dep_crates(&members, &workspace_with_storage(None));
        assert_eq!(current.len(), 1);
        let baseline = EngineDepBaseline::default();
        assert_eq!(engine_dep_findings(&baseline, &current).len(), 1);
    }

    #[test]
    fn a_trait_only_dep_is_not_a_violation() {
        let manifest = parse_manifest(
            "\
[package]
name = \"phoenix-plugin\"

[dependencies]
phoenix-storage-surrealdb = { workspace = true, default-features = false, features = [\"contracts\"] }
",
            "test",
        )
        .unwrap();
        let members = vec![Member {
            package: manifest.package.clone(),
            path: "crates/x/phoenix-plugin".to_string(),
            manifest,
        }];
        let current = engine_dep_crates(&members, &workspace_with_storage(None));
        assert!(current.is_empty());
    }

    #[test]
    fn an_already_baselined_engine_dep_is_not_a_new_violation() {
        let baseline = EngineDepBaseline {
            crates: BTreeSet::from(["phoenix-host".to_string()]),
        };
        let current = BTreeSet::from(["phoenix-host".to_string()]);
        assert_eq!(
            engine_dep_findings(&baseline, &current),
            Vec::<EngineDepViolation>::new()
        );
        let grown = BTreeSet::from(["phoenix-host".to_string(), "phoenix-new".to_string()]);
        let found = engine_dep_findings(&baseline, &grown);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].crate_name, "phoenix-new");
    }

    #[test]
    fn a_file_with_a_surreal_pattern_is_matched() {
        let patterns = surreal_patterns();
        assert!(file_touches_surreal(
            "let result = db.query(sql);",
            &patterns
        ));
        assert!(file_touches_surreal(
            "surrealdb::engine::any::connect",
            &patterns
        ));
        assert!(file_touches_surreal(
            "DEFINE TABLE user SCHEMALESS;",
            &patterns
        ));
        assert!(file_touches_surreal("RELATE user->owns->task;", &patterns));
    }

    #[test]
    fn a_file_without_surreal_patterns_is_not_matched() {
        let patterns = surreal_patterns();
        assert!(!file_touches_surreal("SELECT * FROM user;", &patterns));
        assert!(!file_touches_surreal(
            "fn main() { println!(\"create a table\"); }",
            &patterns
        ));
        assert!(!file_touches_surreal(
            "let query_builder = builder.finish();",
            &patterns
        ));
    }

    #[test]
    fn a_new_surreal_file_is_a_violation_and_a_baselined_one_is_not() {
        let baseline = SurrealFilesBaseline {
            files: BTreeMap::from([(
                "phoenix-a".to_string(),
                BTreeSet::from(["src/store.rs".to_string()]),
            )]),
        };
        let current = BTreeMap::from([
            (
                "phoenix-a".to_string(),
                BTreeSet::from(["src/store.rs".to_string(), "src/new.rs".to_string()]),
            ),
            (
                "phoenix-b".to_string(),
                BTreeSet::from(["src/db.rs".to_string()]),
            ),
        ]);
        let found = surreal_file_findings(&baseline, &current);
        assert_eq!(found.len(), 2);
        assert!(found.contains(&SurrealFileViolation {
            crate_name: "phoenix-a".to_string(),
            file: "src/new.rs".to_string(),
        }));
        assert!(found.contains(&SurrealFileViolation {
            crate_name: "phoenix-b".to_string(),
            file: "src/db.rs".to_string(),
        }));
    }

    #[test]
    fn a_baselined_unused_dep_is_not_a_new_violation() {
        let baseline = UnusedDepsBaseline {
            unused: BTreeMap::from([(
                "phoenix-a".to_string(),
                BTreeSet::from(["phoenix-events".to_string()]),
            )]),
        };
        let current = BTreeMap::from([(
            "phoenix-a".to_string(),
            BTreeSet::from(["phoenix-events".to_string(), "phoenix-memory".to_string()]),
        )]);
        let found = unused_dep_findings(&baseline, &current);
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0],
            UnusedDepViolation {
                crate_name: "phoenix-a".to_string(),
                dependency: "phoenix-memory".to_string(),
            }
        );
    }

    #[test]
    fn a_dep_that_became_used_shrinks_the_ratchet() {
        let baseline = UnusedDepsBaseline {
            unused: BTreeMap::from([(
                "phoenix-a".to_string(),
                BTreeSet::from(["phoenix-events".to_string()]),
            )]),
        };
        let current = BTreeMap::new();
        assert_eq!(
            unused_dep_findings(&baseline, &current),
            Vec::<UnusedDepViolation>::new()
        );
    }

    #[test]
    fn requirements_collect_the_workspace_pin_and_direct_versions() {
        let manifest = parse_manifest(
            "\
[package]
name = \"phoenix-member\"

[dependencies]
surrealdb = { version = \"3.3.4\", optional = true, default-features = false }
",
            "test",
        )
        .unwrap();
        let members = vec![Member {
            package: manifest.package.clone(),
            path: "crates/x/phoenix-member".to_string(),
            manifest,
        }];
        let workspace = BTreeMap::from([(
            "surrealdb".to_string(),
            WorkspaceDependency {
                version: Some("=4.0.0".to_string()),
                default_features: Some(false),
                package: None,
            },
        )]);
        let requirements = surrealdb_requirements(&members, &workspace);
        assert_eq!(
            requirements["=4.0.0"],
            BTreeSet::from(["workspace".to_string()])
        );
        assert_eq!(
            requirements["3.3.4"],
            BTreeSet::from(["phoenix-member".to_string()])
        );
    }

    #[test]
    fn a_new_version_requirement_is_a_violation() {
        let baseline = SurrealVersionsBaseline {
            requirements: BTreeMap::from([(
                "=4.0.0".to_string(),
                BTreeSet::from(["workspace".to_string()]),
            )]),
        };
        let current = BTreeMap::from([
            (
                "=4.0.0".to_string(),
                BTreeSet::from(["workspace".to_string()]),
            ),
            ("2".to_string(), BTreeSet::from(["phoenix-new".to_string()])),
        ]);
        let found = surreal_version_findings(&baseline, &current);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].requirement, "2");
        assert_eq!(found[0].crate_name, "phoenix-new");
    }

    #[test]
    fn only_directories_with_a_manifest_count_as_shims() {
        let directory = tempfile::TempDir::new().unwrap();
        let compat = directory.path().join("compat");
        std::fs::create_dir_all(compat.join("group/phoenix-one/src")).unwrap();
        std::fs::write(compat.join("group/phoenix-one/Cargo.toml"), "[package]\n").unwrap();
        std::fs::create_dir_all(compat.join("group/phoenix-two/src")).unwrap();
        std::fs::write(compat.join("group/phoenix-two/src/lib.rs"), "fn a() {}").unwrap();
        assert_eq!(count_compat_shims(&compat), 1);
    }

    #[test]
    fn a_growing_shim_count_is_a_violation_and_a_shrinking_one_is_not() {
        let baseline = CompatCountBaseline { count: 49 };
        assert!(compat_count_finding(&baseline, 49).is_none());
        assert!(compat_count_finding(&baseline, 48).is_none());
        let found = compat_count_finding(&baseline, 50);
        assert_eq!(
            found,
            Some(CompatCountViolation {
                baseline: 49,
                current: 50,
            })
        );
    }

    #[test]
    fn the_baseline_shapes_round_trip_through_json() {
        let unused = UnusedDepsBaseline {
            unused: BTreeMap::from([(
                "phoenix-runtime".to_string(),
                BTreeSet::from(["phoenix-mcp".to_string()]),
            )]),
        };
        let parsed: UnusedDepsBaseline =
            serde_json::from_str(&serde_json::to_string(&unused).unwrap()).unwrap();
        assert_eq!(parsed, unused);

        let versions = SurrealVersionsBaseline {
            requirements: BTreeMap::from([(
                "=4.0.0".to_string(),
                BTreeSet::from(["workspace".to_string(), "phoenix-cli".to_string()]),
            )]),
        };
        let parsed: SurrealVersionsBaseline =
            serde_json::from_str(&serde_json::to_string(&versions).unwrap()).unwrap();
        assert_eq!(parsed, versions);

        let files: SurrealFilesBaseline =
            serde_json::from_str("{\"files\": {\"phoenix-a\": [\"src/db.rs\"]}}").unwrap();
        assert_eq!(
            files.files["phoenix-a"],
            BTreeSet::from(["src/db.rs".to_string()])
        );

        let empty: EngineDepBaseline = serde_json::from_str("{\"crates\": []}").unwrap();
        assert!(empty.crates.is_empty());
        let count: CompatCountBaseline = serde_json::from_str("{\"count\": 48}").unwrap();
        assert_eq!(count.count, 48);
    }
}
