//! The architecture gates G2–G6.
//!
//! These gates guard the plugin-architecture plan's containment rules. Unlike the
//! boundary matrix, most of them cannot start from a clean declaration, because the
//! workspace already contains the history they regulate. So they are **ratchets**: the
//! first run records current reality into a baseline file, and the gate only fails when
//! a *new* violation appears. Removing a violation is always allowed, and the update
//! tool lowers the baseline to match.
//!
//! The gates:
//!
//! * **G2 engine-dep containment** — a crate may depend on the SurrealDB storage
//!   provider only trait-only (`default-features = false`). The engine features are
//!   for hosts and the provider itself.
//! * **G3 SurrealQL containment** — Surreal-touching source lives in the storage
//!   provider, not scattered across the workspace. File-level snapshot: a file that
//!   already touches Surreal may keep doing so; a new one fails.
//! * **G4 no unused workspace deps** — every declared `phoenix-*` dependency must be
//!   used in the crate's sources. Dead deps are deleted, not inherited.
//! * **G5 single SurrealDB version** — one version requirement for `surrealdb` across
//!   the workspace, pinned in `[workspace.dependencies]`. Ratcheted like the others:
//!   the known skews are recorded, and a new one fails.
//! * **G6 compat-shim burn-down** — the `crates/compat` shim count may only decrease.
//!
//! The baselines live in the `baselines` directory next to this crate as JSON, so a
//! tightened gate is a diff a reviewer can read.
//!
//! # Baseline file formats
//!
//! The binary `phoenix-arch-gates` writes every file below on `--update-baselines` and
//! reads it in check mode; the same files are asserted by the tests in `tests/gates.rs`.
//! The shapes are deliberately flat, so a diff shows exactly which crate gained what:
//!
//! * `g2-engine-deps.json` — `{"crates": ["phoenix-host", ...]}`: the crates whose
//!   manifests pull in [`STORAGE_PROVIDER`] without `default-features = false`.
//! * `g3-surrealql-files.json` — `{"files": {"phoenix-agent": ["src/store.rs"], ...}}`:
//!   the files per crate that touch Surreal, each path relative to the crate's own
//!   directory.
//! * `g4-unused-workspace-deps.json` — `{"unused": {"phoenix-agent": ["phoenix-brain"],
//!   ...}}`: the declared-but-unused `phoenix-*` dependencies per crate.
//! * `g5-surrealdb-versions.json` — `{"requirements": {"=4.0.0": ["workspace",
//!   "phoenix-cli"], ...}}`: every `surrealdb` version requirement in the workspace and
//!   the crates declaring it; the `[workspace.dependencies]` pin is listed under the
//!   name `workspace`.
//! * `g6-compat-shims.json` — `{"count": 49}`: how many shim crates live under
//!   `crates/compat` today.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// The storage provider whose engine features the other crates may not pull in (G2),
/// and the only crate allowed to touch SurrealQL in production code (G3).
pub const STORAGE_PROVIDER: &str = "phoenix-storage-surrealdb";

/// The directory holding the gate baselines, inside this crate.
pub fn baselines_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("baselines")
}

// ---------------------------------------------------------------------------
// Manifest parsing
// ---------------------------------------------------------------------------

/// One dependency entry in a member manifest.
///
/// Cargo writes the same dependency in several shapes: `dep = "1.0"`,
/// `dep = { version = "1.0", features = [...] }` and the workspace-inheriting
/// `dep.workspace = true`. This captures the parts the gates need.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DependencySpec {
    /// The real package name when the manifest renames the dependency.
    #[serde(default)]
    pub package: Option<String>,
    /// The dependency's version requirement, when declared locally.
    #[serde(default)]
    pub version: Option<String>,
    /// The dependency is inherited from `[workspace.dependencies]`.
    #[serde(default)]
    pub workspace: bool,
    /// Whether the dependency's default features are kept. `None` means the manifest
    /// does not say, which Cargo treats as "keep them".
    #[serde(default, rename = "default-features")]
    pub default_features: Option<bool>,
    /// The dependency is only built when a feature enables it.
    #[serde(default)]
    pub optional: bool,
}

impl DependencySpec {
    /// The real package name of the dependency.
    pub fn package_name(&self, key: &str) -> String {
        self.package.clone().unwrap_or_else(|| key.to_string())
    }

    /// Whether the dependency pulls in a package's default features.
    ///
    /// A workspace-inheriting dependency inherits the workspace entry's choice unless
    /// it overrides `default-features` itself.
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

/// A parsed member manifest: the parts of a `Cargo.toml` the gates read.
#[derive(Debug, Clone, Default)]
pub struct MemberManifest {
    /// The crate's package name.
    pub package: String,
    /// The `[dependencies]` entries.
    pub dependencies: BTreeMap<String, DependencySpec>,
    /// The `[dev-dependencies]` entries.
    pub dev_dependencies: BTreeMap<String, DependencySpec>,
    /// The `[build-dependencies]` entries.
    pub build_dependencies: BTreeMap<String, DependencySpec>,
}

impl MemberManifest {
    /// Every dependency across the three sections, with the section it came from.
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

/// Which manifest section a dependency was declared in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencySection {
    /// `[dependencies]`.
    Normal,
    /// `[dev-dependencies]`.
    Dev,
    /// `[build-dependencies]`.
    Build,
}

#[derive(Debug, thiserror::Error)]
pub enum GateError {
    #[error("could not read {0}: {1}")]
    Io(String, String),
    #[error("could not parse {0}: {1}")]
    Parse(String, String),
}

/// Parse a member manifest from TOML text.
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
        Simple(#[allow(dead_code)] String),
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

/// Read and parse one member manifest from disk.
pub fn load_manifest(path: &Path) -> Result<MemberManifest, GateError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| GateError::Io(path.display().to_string(), error.to_string()))?;
    parse_manifest(&contents, &path.display().to_string())
}

/// A workspace member: the crate's name, where its manifest lives, and its parsed
/// manifest.
#[derive(Debug, Clone)]
pub struct Member {
    /// The crate's package name.
    pub package: String,
    /// The member path from the root manifest, relative to the repository root.
    pub member_path: String,
    /// The parsed manifest.
    pub manifest: MemberManifest,
}

/// The `[workspace.dependencies]` entries the gates need to resolve inheritance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDependency {
    /// The version requirement, when the entry declares one.
    #[serde(default)]
    pub version: Option<String>,
    /// Whether the entry keeps the package's default features.
    #[serde(default)]
    pub default_features: Option<bool>,
}

/// The member manifests of the workspace, read from disk.
///
/// Members whose manifest cannot be parsed are reported as an error: a manifest the
/// gates cannot read is a manifest nobody can build.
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
    for member_path in raw.workspace.members {
        let manifest_path = root.join(&member_path).join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let manifest = load_manifest(&manifest_path)?;
        members.push(Member {
            package: manifest.package.clone(),
            member_path: member_path.replace('\\', "/"),
            manifest,
        });
    }
    Ok(members)
}

/// The `[workspace.dependencies]` entries, by dependency key.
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
        Simple(#[allow(dead_code)] String),
        Detailed {
            #[serde(default)]
            version: Option<String>,
            #[serde(default, rename = "default-features")]
            default_features: Option<bool>,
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
            },
            RawDependency::Detailed {
                version,
                default_features,
            } => WorkspaceDependency {
                version,
                default_features,
            },
        };
        dependencies.insert(key, entry);
    }
    Ok(dependencies)
}

// ---------------------------------------------------------------------------
// G2 — engine-dep containment
// ---------------------------------------------------------------------------

/// The recorded G2 baseline: crates that pull in the storage engine today.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineDepBaseline {
    /// The crates depending on the storage provider without `default-features = false`.
    #[serde(default)]
    pub crates: BTreeSet<String>,
}

/// A crate pulling in the storage engine that the baseline does not record.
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

/// The crates whose manifest pulls in the storage engine's default features.
///
/// The engine features are for hosts and the storage provider itself. Every other
/// crate must take the trait-only build (`default-features = false`).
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

/// The G2 violations: engine dependencies the baseline does not record yet.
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

// ---------------------------------------------------------------------------
// G3 — SurrealQL containment
// ---------------------------------------------------------------------------

/// The recorded G3 baseline: the files that touch Surreal today.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurrealFilesBaseline {
    /// The files per crate that already touch Surreal.
    #[serde(default)]
    pub files: BTreeMap<String, BTreeSet<String>>,
}

/// A file touching Surreal that the baseline does not record.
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

/// The source patterns that mean a file touches Surreal.
///
/// A file counts when it issues a query (`.query(`), names the driver
/// (`surrealdb::`), or carries a SurrealQL schema or graph statement inline. Plain
/// query strings are reached through `.query(`, so bare SQL words are not patterns of
/// their own: they would flag every comment that says "select" in capitals.
pub fn surreal_patterns() -> Vec<Regex> {
    [r"\.query\(", r"surrealdb::", r"DEFINE TABLE", r"RELATE "]
        .iter()
        .map(|pattern| Regex::new(pattern).expect("the SurrealQL pattern is valid"))
        .collect()
}

/// Whether a file's contents touch Surreal.
pub fn file_touches_surreal(contents: &str, patterns: &[Regex]) -> bool {
    contents
        .lines()
        .any(|line| patterns.iter().any(|pattern| pattern.is_match(line)))
}

/// The files per crate that touch Surreal, across the workspace members.
///
/// The storage provider itself is exempt: it is where Surreal code is *supposed* to
/// live. Files are recorded relative to the member's own directory. The repository
/// root is passed explicitly, so the gate works from any working directory.
pub fn surreal_files(repo_root: &Path, members: &[Member]) -> BTreeMap<String, BTreeSet<String>> {
    let patterns = surreal_patterns();
    let mut files: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for member in members {
        if member.package == STORAGE_PROVIDER {
            continue;
        }
        let root = repo_root.join(&member.member_path);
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

/// The G3 violations: files touching Surreal that the baseline does not record.
pub fn surreal_file_findings(
    baseline: &SurrealFilesBaseline,
    current: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<SurrealFileViolation> {
    let mut found = Vec::new();
    for (crate_name, files) in current {
        let recorded = baseline.files.get(crate_name);
        for file in files {
            let known = recorded
                .map(|recorded| recorded.contains(file))
                .unwrap_or(false);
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

// ---------------------------------------------------------------------------
// G4 — no unused workspace deps
// ---------------------------------------------------------------------------

/// The recorded G4 baseline: the dependencies known to be unused today.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnusedDepsBaseline {
    /// The unused `phoenix-*` dependencies per crate.
    #[serde(default)]
    pub unused: BTreeMap<String, BTreeSet<String>>,
}

/// A declared-but-unused dependency that the baseline does not record.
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

/// The lib name of a workspace crate: `phoenix-events` becomes `phoenix_events`.
pub fn lib_name(crate_name: &str) -> String {
    crate_name.replace('-', "_")
}

/// Whether a source file uses a crate by its lib name.
///
/// The check mirrors a source grep: a path (`phoenix_x::`), a root re-export
/// (`use phoenix_x;`) or an alias (`use phoenix_x as ...`). A prose mention with
/// hyphens in a doc comment does not count, because the hyphenated form never
/// compiles, and a longer name does not count either: `use phoenix_x_extra::Thing;`
/// is not a use of `phoenix_x`.
pub fn source_uses_crate(contents: &str, lib: &str) -> bool {
    let path_use = format!("{lib}::");
    let root_use = format!("use {lib};");
    let alias_use = format!("use {lib} as ");
    contents.contains(&path_use) || contents.contains(&root_use) || contents.contains(&alias_use)
}

/// Whether a file is part of the search scope for a dependency section.
///
/// Normal dependencies are used by `src`; dev dependencies may also be used by
/// `tests`, `benches` and `examples`; build dependencies by `build.rs`.
fn file_in_dependency_scope(relative_path: &str, section: DependencySection) -> bool {
    match section {
        DependencySection::Normal => relative_path.starts_with("src/"),
        DependencySection::Dev => {
            relative_path.starts_with("src/")
                || relative_path.starts_with("tests/")
                || relative_path.starts_with("benches/")
                || relative_path.starts_with("examples/")
        }
        DependencySection::Build => relative_path == "build.rs",
    }
}

/// The declared-but-unused `phoenix-*` dependencies per crate.
///
/// A dependency counts as used when some source file in its scope mentions the crate
/// by lib name. Every other declared `phoenix-*` dependency is dead weight. The
/// repository root is passed explicitly, so the gate works from any working directory.
pub fn unused_workspace_deps(
    repo_root: &Path,
    members: &[Member],
) -> BTreeMap<String, BTreeSet<String>> {
    let mut unused: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for member in members {
        for (section, key, spec) in member.manifest.all_dependencies() {
            let name = spec.package_name(&key);
            // Every `phoenix-*` dependency is a workspace crate; the workspace has no
            // published crates by that prefix from elsewhere.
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
            let member_root = repo_root.join(&member.member_path);
            let mut used = false;
            for entry in walkdir::WalkDir::new(&member_root)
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

/// The G4 violations: unused dependencies the baseline does not record.
pub fn unused_dep_findings(
    baseline: &UnusedDepsBaseline,
    current: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<UnusedDepViolation> {
    let mut found = Vec::new();
    for (crate_name, deps) in current {
        let recorded = baseline.unused.get(crate_name);
        for dependency in deps {
            let known = recorded
                .map(|recorded| recorded.contains(dependency))
                .unwrap_or(false);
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

// ---------------------------------------------------------------------------
// G5 — single SurrealDB version
// ---------------------------------------------------------------------------

/// The recorded G5 baseline: the SurrealDB version requirements known today.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurrealVersionsBaseline {
    /// The version requirement, and the crates (or `workspace`) declaring it.
    #[serde(default)]
    pub requirements: BTreeMap<String, BTreeSet<String>>,
}

/// A SurrealDB version requirement that the baseline does not record.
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

/// The SurrealDB version requirements across the workspace.
///
/// A member that inherits `surrealdb` from the workspace records the workspace's
/// requirement. The workspace pin itself is recorded under the name `workspace`, so
/// the baseline shows the full picture: exactly one requirement is the goal.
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

/// The G5 violations: version requirements the baseline does not record.
pub fn surreal_version_findings(
    baseline: &SurrealVersionsBaseline,
    current: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<SurrealVersionViolation> {
    let mut found = Vec::new();
    for (requirement, crates) in current {
        let recorded = baseline.requirements.get(requirement);
        for crate_name in crates {
            let known = recorded
                .map(|recorded| recorded.contains(crate_name))
                .unwrap_or(false);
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

// ---------------------------------------------------------------------------
// G6 — compat-shim burn-down
// ---------------------------------------------------------------------------

/// The recorded G6 baseline: how many compat shims exist today.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompatCountBaseline {
    /// The number of shim crates under `crates/compat`.
    #[serde(default)]
    pub count: u64,
}

/// A compat directory: a directory under `crates/compat` holding a crate.
///
/// Only directories with a manifest count. The group directories (`desktop`,
/// `memory/graph`) are structure, not shims, and nested source directories are not
/// crates of their own.
pub fn count_compat_shims(compat_dir: &Path) -> u64 {
    walkdir::WalkDir::new(compat_dir)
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
        .count() as u64
}

/// The G6 violation: more compat shims than the baseline records.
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

/// The G6 violation, if the shim count grew. Shrinking is always allowed.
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

#[cfg(test)]
mod tests {
    use super::*;

    // -- manifest parsing ---------------------------------------------------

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
    fn default_features_default_to_kept_unless_overridden() {
        let workspace_entry = WorkspaceDependency {
            version: Some("=4.0.0".to_string()),
            default_features: Some(false),
        };
        let mut inherited = DependencySpec::default();
        inherited.workspace = true;
        // The workspace entry says `default-features = false`, so inheritance keeps it.
        assert!(!inherited.keeps_default_features(workspace_entry.default_features));
        // The manifest overriding it back on pulls the default features in.
        let mut overridden = DependencySpec::default();
        overridden.workspace = true;
        overridden.default_features = Some(true);
        assert!(overridden.keeps_default_features(Some(false)));
        // A direct dependency without `default-features = false` keeps them.
        let direct = DependencySpec {
            version: Some("1".to_string()),
            ..DependencySpec::default()
        };
        assert!(direct.keeps_default_features(None));
    }

    // -- usage detection ----------------------------------------------------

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
        // The hyphenated form is documentation, not a dependency on the lib.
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

    // -- G2 -----------------------------------------------------------------

    fn workspace_with_storage(
        default_features: Option<bool>,
    ) -> BTreeMap<String, WorkspaceDependency> {
        BTreeMap::from([(
            STORAGE_PROVIDER.to_string(),
            WorkspaceDependency {
                version: None,
                default_features,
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
            member_path: "crates/x/phoenix-plugin".to_string(),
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
            member_path: "crates/x/phoenix-plugin".to_string(),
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
        assert!(engine_dep_findings(&baseline, &current).is_empty());
        let grown = BTreeSet::from(["phoenix-host".to_string(), "phoenix-new".to_string()]);
        let found = engine_dep_findings(&baseline, &grown);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].crate_name, "phoenix-new");
    }

    // -- G3 -----------------------------------------------------------------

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
        // A bare SQL string is reached through `.query(`, so on its own it does not put
        // a file on the G3 list.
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

    // -- G4 -----------------------------------------------------------------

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
        assert!(unused_dep_findings(&baseline, &current).is_empty());
    }

    // -- G5 -----------------------------------------------------------------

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
            member_path: "crates/x/phoenix-member".to_string(),
            manifest,
        }];
        let workspace = BTreeMap::from([(
            "surrealdb".to_string(),
            WorkspaceDependency {
                version: Some("=4.0.0".to_string()),
                default_features: Some(false),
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

    // -- G6 -----------------------------------------------------------------

    #[test]
    fn only_directories_with_a_manifest_count_as_shims() {
        let directory = tempfile::TempDir::new().unwrap();
        let compat = directory.path().join("compat");
        std::fs::create_dir_all(compat.join("group/phoenix-one/src")).unwrap();
        std::fs::write(compat.join("group/phoenix-one/Cargo.toml"), "[package]\n").unwrap();
        // A group directory without a manifest is structure, not a shim.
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

    // -- baseline file shapes ------------------------------------------------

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

        // The committed shape: files grouped per crate, paths relative to the crate.
        let files: SurrealFilesBaseline =
            serde_json::from_str("{\"files\": {\"phoenix-a\": [\"src/db.rs\"]}}").unwrap();
        assert_eq!(
            files.files["phoenix-a"],
            BTreeSet::from(["src/db.rs".to_string()])
        );

        // An empty baseline is the shape the first run starts from, and it must parse.
        let empty: EngineDepBaseline = serde_json::from_str("{\"crates\": []}").unwrap();
        assert!(empty.crates.is_empty());
        let count: CompatCountBaseline = serde_json::from_str("{\"count\": 48}").unwrap();
        assert_eq!(count.count, 48);
    }
}
