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
//! * **G7 one owner per concern** — a concern may not gain a second owner, and the
//!   crate that owns it may not stop owning it. The concerns are named by the
//!   symbols that mark them, so the gate is objective rather than a judgement.
//! * **G8 no new unreachable crates** — a workspace member that nothing depends on
//!   may not be added. The ones that exist today are recorded, and each has to be
//!   wired up or removed.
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
//! * `g7-concern-owners.json` — `{"owners": {"provider wire formats": ["phoenix-agent-ai",
//!   ...], ...}}`: the crates that define each concern's markers today.
//! * `g8-unreachable-crates.json` — `{"crates": ["phoenix-agent-runtime", ...]}`: the
//!   workspace members nothing depends on today.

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

/// The crates in the tree, whether or not the workspace lists them.
///
/// The workspace members are only part of the tree: the experimental zone holds
/// crates that are path dependencies but not members, and one of them shares
/// seventy-six type names with the rest of the tree. A gate that only reads the
/// members is blind to a quarter of the duplication, so the tree is the scope.
pub fn tree_crates(repo_root: &Path) -> Vec<Member> {
    let mut crates = Vec::new();
    for path in crates_in_the_tree(repo_root) {
        let manifest_path = repo_root.join(&path).join("Cargo.toml");
        let Ok(manifest) = load_manifest(&manifest_path) else {
            continue;
        };
        crates.push(Member {
            package: manifest.package.clone(),
            member_path: path,
            manifest,
        });
    }
    crates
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
    // `surrealdb::` means the engine is being used directly. The storage
    // provider's own path is `phoenix_storage_surrealdb::`, and a crate that
    // calls the provider is not reaching for the engine — it is asking the
    // provider, which is the whole point of the provider existing. So the
    // engine's name only counts when it is not the provider's.
    [
        r"\.query\(",
        r"(?:^|[^_A-Za-z0-9])surrealdb::",
        r"DEFINE TABLE",
        r"RELATE ",
    ]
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

// ---------------------------------------------------------------------------
// G7 — one owner per concern
// ---------------------------------------------------------------------------

/// A concern whose implementation must have a single owner.
///
/// A concern is named by the symbols that mark it. The marker is what makes the
/// gate objective: the gate looks for the symbols, not for a judgement about the
/// code. The owner is the crate the concern belongs to; the crates that shadow
/// it today are recorded in the baseline, and each one has to go.
#[derive(Debug, Clone, Copy)]
pub struct Concern {
    /// The concern's name, as `docs/CRATE_OWNERS.md` names it.
    pub name: &'static str,
    /// The crate that owns the concern.
    pub owner: &'static str,
    /// The symbols that mark the concern.
    pub markers: &'static [&'static str],
}

/// The concerns the gate watches.
///
/// Each one is a concern the survey found owned more than once. The owner is
/// where the concern belongs; the crates that also define the markers today are
/// in the baseline and are the shadows the consolidation has to remove.
pub const CONCERNS: &[Concern] = &[
    Concern {
        name: "provider wire formats",
        owner: "phoenix-provider-types",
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
            // The other terminal stack names its theme differently; both spellings
            // mark the same concern.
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
        owner: "phoenix-storage-surrealdb",
        markers: &["HashingEmbedding", "HashingEmbedder"],
    },
    Concern {
        name: "rank fusion",
        owner: "phoenix-memory",
        markers: &["RRF_K", "rrf_fuse", "rrf_score", "reciprocal_rank_fusion"],
    },
    Concern {
        name: "conversation compaction",
        owner: "phoenix-agent",
        markers: &["prune_tool_results", "deterministic_summary"],
    },
    Concern {
        // The bot: what it is, what it may do, what it knows, what it has done.
        //
        // The concern is one crate's, and the markers are the words that spell
        // it. A second crate that declares one of them is not "similar" — it is
        // a second copy of a thing that has one owner.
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
        // A card is a card. One board, one card type, one column vocabulary.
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
        // A conversation is a conversation: a room, a message, a thread.
        name: "message thread",
        owner: "phoenix-messages",
        markers: &["ChatMessage", "GroupRoom", "DmThread", "RoomMode"],
    },
];

/// The recorded G7 baseline: the files that define each concern's markers today.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConcernBaseline {
    /// The owning files per concern, grouped by the crate that owns them.
    #[serde(default)]
    pub owners: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
}

/// A concern whose owner changed in a way the baseline does not record.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConcernViolation {
    /// The concern's name.
    pub concern: String,
    /// The crate that now owns one of the concern's markers.
    pub crate_name: String,
    /// Why the baseline does not accept it.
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

/// The pattern that finds a marker in a source file.
fn marker_pattern(marker: &str) -> Regex {
    Regex::new(&format!(
        r"\b(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:async\s+)?(?:unsafe\s+)?(?:fn|struct|enum|trait|type|union|const)\s+{}\b",
        regex::escape(marker)
    ))
    .expect("a marker pattern compiles")
}

/// The files that define each concern's markers, grouped by the owning crate.
///
/// The file is the unit, not the crate: a concern duplicated *inside* one crate
/// — two CDP clients in `phoenix-browser`, two HTML→text converters in
/// `phoenix-web` — is the same duplication as one spread across two crates,
/// and a crate-level count would hide it.
pub fn concern_owners(
    root: &Path,
    members: &[Member],
) -> BTreeMap<String, BTreeMap<String, BTreeSet<String>>> {
    let mut owners: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for concern in CONCERNS {
        let patterns = concern
            .markers
            .iter()
            .map(|marker| marker_pattern(marker))
            .collect::<Vec<_>>();
        let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for member in members {
            let member_root = root.join(&member.member_path);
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
                    .any(|component| {
                        let name = component.as_os_str();
                        name == "target" || name == "vendor"
                    })
                {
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

/// The G7 violations: an owner the baseline does not record, or a concern that lost its owner.
///
/// A crate that starts owning a concern is a new shadow. A crate that starts
/// owning it in a *second file* is the same concern duplicated inside one crate.
/// A concern whose canonical owner no longer owns it is a concern that lost its
/// home — the failure mode a consolidation is most likely to cause.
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
            // The owner may grow: a concern with thirty types lives in more
            // than one file, and the owner adding a file is not a second copy.
            // A *shadow* may not: a shadow that gains a file is a second
            // implementation of the concern, which is what the concern is for.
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

// ---------------------------------------------------------------------------
// G8 — no new unreachable crates
// ---------------------------------------------------------------------------

/// The recorded G8 baseline: the members nothing depends on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreachableCrateBaseline {
    /// The crates with no in-workspace consumer.
    #[serde(default)]
    pub crates: BTreeSet<String>,
}

/// A crate that has no consumer and the baseline does not record.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnreachableCrateViolation {
    /// The crate nothing depends on.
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

/// The members that no other member depends on.
///
/// The check is deliberately static and conservative: a crate that only another
/// unreachable crate depends on still counts as reachable, because the plugin
/// host loads a plugin by identity rather than by dependency.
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

/// The G8 violations: an unreachable crate the baseline does not record.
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

/// A crate that is built but mounted by nobody, and why that is acceptable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnwiredDeclaration {
    /// The crate's package name.
    pub name: String,
    /// Whether it holds a feature nobody else has, or a copy.
    pub reason: String,
    /// The explanation a reviewer reads.
    pub detail: String,
}

/// The manifest that declares the unwired crates.
pub const UNWIRED_MANIFEST: &str = "unwired-crates.toml";

/// Read the declarations of the unwired crates.
///
/// A crate without a consumer is not dead code waiting to be swept up: it is a
/// feature that was written and never wired in. Deleting one loses that work, so
/// the list is explicit, with a reason, and a reviewer can read it.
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
    let contents = std::fs::read_to_string(manifest_path).map_err(|error| {
        GateError::Io(
            manifest_path.display().to_string(),
            error.to_string(),
        )
    })?;
    let raw: Raw = toml::from_str(&contents).map_err(|error| {
        GateError::Parse(
            manifest_path.display().to_string(),
            error.to_string(),
        )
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

/// The G8 findings: an unreachable crate nobody declared.
pub fn undeclared_unwired_findings(
    current: &BTreeSet<String>,
    declared: &[UnwiredDeclaration],
) -> Vec<UnreachableCrateViolation> {
    let mut found = Vec::new();
    for crate_name in current {
        if !declared
            .iter()
            .any(|entry| &entry.name == crate_name)
        {
            found.push(UnreachableCrateViolation {
                crate_name: crate_name.clone(),
            });
        }
    }
    found.sort();
    found
}

// ---------------------------------------------------------------------------
// G9 — every compat shim resolves
// ---------------------------------------------------------------------------

/// A compat shim and the module it re-exports.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ShimTarget {
    /// The shim's package name.
    pub shim: String,
    /// The crate the shim re-exports.
    pub target_crate: String,
    /// The module the shim re-exports.
    pub module: Option<String>,
}

/// A compat shim whose re-export no longer resolves.
///
/// A shim is a name that keeps old code compiling. If the module behind it is
/// gone, the name resolves to nothing and the shim is a lie — so this is an
/// absolute check, not a ratchet: a shim that does not resolve is wrong at once,
/// whether it appeared today or a year ago.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnresolvedShim {
    /// The shim's package name.
    pub shim: String,
    /// The crate and module it pointed at.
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

/// The re-export every compat shim publishes.
pub fn compat_shim_targets(
    repo_root: &Path,
    members: &[Member],
) -> Vec<ShimTarget> {
    let compat = repo_root.join("crates").join("compat");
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
        for found in Regex::new(r"pub\s+use\s+([a-z0-9_]+)(?:::([a-z0-9_]+))?\s*::\*;")
            .expect("the shim pattern compiles")
            .captures_iter(&contents)
        {
            targets.push(ShimTarget {
                shim: name.clone(),
                target_crate: found.get(1).map(|value| value.as_str().to_string()).unwrap_or_default(),
                module: found.get(2).map(|value| value.as_str().to_string()),
            });
        }
    }
    let _ = members;
    targets.sort();
    targets
}

/// The package name a manifest declares.
fn member_package_name(manifest: &Path) -> Option<String> {
    let contents = std::fs::read_to_string(manifest).ok()?;
    Regex::new(r#"(?m)^name\s*=\s*"([^"]+)""#)
        .ok()?
        .captures(&contents)
        .and_then(|found| found.get(1).map(|value| value.as_str().to_string()))
}

/// The G9 findings: shims whose re-export is gone.
pub fn unresolved_shim_findings(
    repo_root: &Path,
    members: &[Member],
) -> Vec<UnresolvedShim> {
    let mut found = Vec::new();
    for target in compat_shim_targets(repo_root, members) {
        let Some(member) = members
            .iter()
            .find(|member| member.package == target.target_crate)
        else {
            // The shim re-exports something outside the workspace; that is not a
            // crate this gate owns.
            continue;
        };
        let root = repo_root.join(&member.member_path).join("src");
        let Some(module) = target.module.as_deref() else {
            // The whole crate is re-exported; the crate itself is the check.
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
        // The module may be declared inline in the crate root.
        let Ok(root_contents) = std::fs::read_to_string(root.join("lib.rs")) else {
            found.push(UnresolvedShim {
                shim: target.shim.clone(),
                target: format!("{}::{}", target.target_crate, module),
            });
            continue;
        };
        let declared = Regex::new(&format!(
            r"(?m)^\s*pub\s+mod\s+{module}\b"
        ))
        .expect("a module pattern compiles")
        .is_match(&root_contents);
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

// ---------------------------------------------------------------------------
// G10 — every crate says what it is
// ---------------------------------------------------------------------------

/// The manifest that declares every crate.
pub const OWNERS_MANIFEST: &str = "crates/OWNERS.toml";

/// The roles a crate may hold.
pub const CRATE_ROLES: &[&str] = &[
    "contract", "engine", "surface", "bundle", "toolkit", "root", "zone",
];

/// The states a crate may be in.
pub const CRATE_STATUSES: &[&str] = &[
    "live", "wired", "wired-pending", "parked", "planned",
];

/// A crate's declaration in the owners manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateDeclaration {
    /// The crate's package name.
    pub name: String,
    /// Where it lives, relative to the repository root.
    pub path: String,
    /// What it is in the architecture.
    pub role: String,
    /// Whether anything mounts it.
    pub status: String,
    /// The concern it serves.
    pub concern: String,
    /// The crate that owns that concern.
    pub owner: String,
    /// The crates that serve the same concern.
    pub shadows: Vec<String>,
    /// Why a crate that nothing mounts is still here.
    pub reason: Option<String>,
}

/// A crate the manifest does not declare, or declares wrongly.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CrateDeclarationViolation {
    /// The crate's name, or its path when it has no name yet.
    pub crate_name: String,
    /// What is wrong with it.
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

/// Read the owners manifest.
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
    let contents = std::fs::read_to_string(manifest_path).map_err(|error| {
        GateError::Io(
            manifest_path.display().to_string(),
            error.to_string(),
        )
    })?;
    let raw: Raw = toml::from_str(&contents).map_err(|error| {
        GateError::Parse(
            manifest_path.display().to_string(),
            error.to_string(),
        )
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

/// The crates that live in the tree, whether or not anything points at them.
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
        if path
            .components()
            .any(|component| {
                let name = component.as_os_str();
                name == "target" || name == "vendor"
            })
        {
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

/// The G10 findings: crates the manifest does not declare, or declares wrongly.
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
                reason: format!("its status `{}` is not one of the known states", entry.status),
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
        // A crate that nothing mounts has to say why it is still here.
        if entry.status == "parked" && entry.reason.as_deref().is_none_or(str::is_empty) {
            found.push(CrateDeclarationViolation {
                crate_name: entry.name.clone(),
                reason: "it is parked but gives no reason".to_string(),
            });
        }
    }

    // A declaration that points at a crate which is not there is stale.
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

/// The G11 findings: a crate that shadows another owner without saying so.
///
/// A reader who opens a crate has to be able to tell, from its description,
/// that the implementation lives somewhere else — otherwise the second copy is
/// invisible and the first one is the only one anybody finds.
pub fn shadow_description_findings(
    repo_root: &Path,
    declared: &[CrateDeclaration],
) -> Vec<CrateDeclarationViolation> {
    let mut found = Vec::new();
    for entry in declared {
        // The owner of a concern does not shadow it: it *is* it.
        if entry.shadows.is_empty() || entry.owner == entry.name {
            continue;
        }
        let manifest = repo_root.join(&entry.path).join("Cargo.toml");
        let Ok(contents) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        let description = Regex::new(r#"(?m)^description\s*=\s*"([^"]*)""#)
            .ok()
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

// ---------------------------------------------------------------------------
// G12 — every shared name has a decision
// ---------------------------------------------------------------------------

/// The manifest that decides what happens to each shared type name.
pub const VOCABULARY_MANIFEST: &str = "crates/kernel/phoenix-arch-tests/shared-vocabulary.toml";

/// What to do about a name that more than one crate declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VocabularyDecision {
    /// The name.
    pub name: String,
    /// `same`, `boundary` or `different`.
    pub decision: String,
    /// The crate that owns it, for a `same` decision.
    pub owner: Option<String>,
    /// The concern it belongs to, for a `same` decision.
    pub concern: Option<String>,
    /// The crates that declare it.
    pub crates: Vec<String>,
}

/// A shared name nobody decided about, or a decision the tree does not keep.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VocabularyViolation {
    /// The name.
    pub name: String,
    /// What is wrong with it.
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

/// Read the decisions.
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
    let contents = std::fs::read_to_string(manifest_path).map_err(|error| {
        GateError::Io(
            manifest_path.display().to_string(),
            error.to_string(),
        )
    })?;
    let raw: Raw = toml::from_str(&contents).map_err(|error| {
        GateError::Parse(
            manifest_path.display().to_string(),
            error.to_string(),
        )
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

/// The crates that *declare* each public type name.
///
/// A crate that says `pub type Usage = phoenix_core::Usage;` is using the type,
/// not declaring a second one, so only the real declarations count here.
pub fn declared_type_names(repo_root: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let pattern = Regex::new(
        r"(?m)^\s*pub(?:\([^)]*\))?\s+(?:struct|enum|trait|union)\s+([A-Z][A-Za-z0-9_]*)",
    )
    .expect("the type pattern compiles");
    let mut declared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for member in tree_crates(repo_root) {
        let member_root = repo_root.join(&member.member_path);
        for entry in walkdir::WalkDir::new(&member_root)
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

/// The recorded G12 baseline: the shared names that break their decision today.
///
/// The decision table says what *should* be true; the baseline says what is
/// still true. A name that starts breaking its decision fails the gate, and a
/// collapse lowers the baseline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabularyBaseline {
    /// The names that break their decision.
    #[serde(default)]
    pub names: BTreeSet<String>,
}

/// The G12 violations: a shared name with no decision, or a decision the tree breaks.
///
/// A `same` decision is a promise that only the owner declares the name: every
/// other crate uses it. That is what makes the collapse checkable — a second
/// declaration is a second copy, and the gate says so.
pub fn vocabulary_findings(
    repo_root: &Path,
    decisions: &[VocabularyDecision],
) -> Vec<VocabularyViolation> {
    let declared = declared_type_names(repo_root);
    let mut found = Vec::new();

    let decided = decisions
        .iter()
        .map(|decision| decision.name.as_str())
        .collect::<std::collections::BTreeSet<_>>();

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
                // The crates that agreed to share it are the ones the promise is
                // about: the owner declares it, and the others use it. A crate
                // that declares a name of its own is a different concept and
                // belongs in a `different` decision.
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

/// The G12 violations the baseline does not record.
///
/// The ratchet shape: a name that starts breaking its decision fails, and a
/// collapse lowers the baseline. A name that stops breaking it is always
/// allowed.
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

// ---------------------------------------------------------------------------
// G13 — the bot vocabulary has one owner
// ---------------------------------------------------------------------------

/// The bot's vocabulary, and the crate that owns each name.
///
/// A bot is an identity, a soul, a set of capabilities, a health, an inbox, a
/// set of routines and a history. Every one of those words has exactly one
/// owner, and this is the list.
///
/// The state machine and the patch live in the kernel, because the storage
/// layer validates against them. Everything else lives with the bot.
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

/// A bot name that more than one crate declares.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotVocabularyViolation {
    /// The name.
    pub name: String,
    /// What is wrong with it.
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

/// The G13 findings: a bot name declared by a crate that does not own it.
///
/// A re-export is not a declaration: a crate that says `pub use
/// phoenix_bot::BotProfile` is *using* the bot's word, and that is exactly
/// what it should do.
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

// ---------------------------------------------------------------------------
// G14 — a bot fact is a measurement
// ---------------------------------------------------------------------------

/// The values a bot's own code must never state as a fact.
///
/// Each of these was a constant that stood in for a measurement: a perfect
/// reputation for a bot that had never run, a kill switch that was always
/// off, an inbox that was always empty. The bot's numbers come from the rows
/// now, and these are the literals that would mean they had stopped.
pub const FABRICATED_BOT_FACTS: &[(&str, &str)] = &[
    (r"reputation_score:\s*100", "a perfect reputation for every bot"),
    (r#"reputation_tier:\s*"gold""#, "a gold tier for every bot"),
    (r"success_rate_percent:\s*100\.0", "a perfect success rate for every bot"),
    (r"kill_switch:\s*false", "a kill switch that is always off"),
    (r"stale:\s*0,", "a fleet with no stale bots"),
    (r"dead:\s*0,", "a fleet with no dead bots"),
];

/// The bot crate's source files.
fn bot_crate_files(repo_root: &Path) -> Vec<(String, String)> {
    let root = repo_root.join("crates").join("plugins").join("work").join("phoenix-bot");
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

/// A fabricated fact the bot's own code states.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotFactViolation {
    /// The file it is in.
    pub file: String,
    /// What it states.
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

/// The G14 findings: a bot fact that is a constant where a measurement exists.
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

// ---------------------------------------------------------------------------
// G15 — no unreachable public symbol in the bot crate
// ---------------------------------------------------------------------------

/// A public symbol in the bot crate that nothing uses.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotReachabilityViolation {
    /// The symbol's name.
    pub name: String,
    /// Where it is declared.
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

/// The public symbols the bot crate publishes.
///
/// A `pub(crate)` item is not published: it is the crate's own business, and
/// nobody outside can name it.
pub fn bot_public_symbols(repo_root: &Path) -> Vec<(String, String)> {
    let pattern = Regex::new(
        r"(?m)^\s*pub\s+(?:async\s+)?(?:fn|struct|enum|trait|const|static|type)\s+([A-Za-z_][A-Za-z0-9_]*)",
    )
    .expect("the public-symbol pattern compiles");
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

/// The G15 findings: a public symbol in the bot crate that nothing reaches.
///
/// A symbol is *reached* when a file other than the one that declares it
/// names it. A symbol only its own file names is either private in all but
/// name, or a promise to a reader that nobody keeps — so it should not be
/// public until somebody needs it.
pub fn bot_reachability_findings(repo_root: &Path) -> Vec<BotReachabilityViolation> {
    let symbols = bot_public_symbols(repo_root);
    if symbols.is_empty() {
        return Vec::new();
    }
    // Every file in the tree, so a name can be looked for outside its own file.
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
        // The declaring file, as the tree spells it.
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

/// The recorded G15 baseline: the public symbols the bot crate publishes and
/// nothing uses.
///
/// The bot crate had seventeen of them. Each one is either used by a consumer
/// or removed, with its feature preserved somewhere the gate can see.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotReachabilityBaseline {
    /// The names that nothing reaches.
    #[serde(default)]
    pub names: BTreeSet<String>,
}

/// The G15 violations: a public symbol nothing reaches.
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

// ---------------------------------------------------------------------------
// G16 — no advertised capability without a surface
// ---------------------------------------------------------------------------

/// The capabilities the bot plugin advertises, and the route that serves each.
///
/// A capability in a manifest is a promise. A promise with nothing behind it
/// is the kind of thing an operator discovers by waiting for a button that
/// never appears.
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

/// A capability the plugin advertises and nothing serves.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotCapabilityViolation {
    /// The capability.
    pub capability: String,
    /// What is missing.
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

/// The G16 findings: an advertised capability with no surface behind it.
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

// ---------------------------------------------------------------------------
// G17 — one owner label
// ---------------------------------------------------------------------------

/// The G17 findings: a file that writes the local owner label as a literal.
///
/// The owner a store is opened under and the owner a request runs as must be
/// the same label. A scoped turn re-scopes every repository to the request's
/// owner, so a store opened under a different label makes the row invisible to
/// the turn that asks for it — and the bot that was just created cannot be
/// found.
///
/// The label is therefore one constant, `LOCAL_OWNER_SCOPE`, and it is written
/// as a constant. A literal is a second label waiting to drift.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct OwnerLabelViolation {
    /// The file.
    pub file: String,
    /// What is wrong with it.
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

/// The G17 findings: a local owner label written as a literal.
pub fn owner_label_findings(repo_root: &Path) -> Vec<OwnerLabelViolation> {
    let literal = Regex::new(
        r#"(?:open_in_memory|store_for_owner|scoped_to)\(\s*"(local(?:-user)?)""#,
    )
    .expect("the owner pattern compiles");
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

/// The schema that defines the datastore's tables.
///
/// The storage provider owns the schema; the gate reads it rather than
/// trusting a hand-written list, because a second store would be a table
/// nobody declared.
pub const SCHEMA_MANIFEST: &str =
    "crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs";

/// A concern's store, and the fields that only that store can have.
///
/// The marker is what makes the gate objective: a table that declares all of
/// a concern's marker fields holds that concern's data. The canonical table
/// is where the concern belongs; any other holder is a second store.
pub const CONCERN_STORES: &[(&str, &str, &[&str])] = &[
    // A card is a task row pinned to a board scope.
    ("kanban board", "task", &["board_id"]),
    // A project is a phoenix_project row with a company and a folder.
    (
        "project directory",
        "phoenix_project",
        &["company_id", "folder"],
    ),
    // A message is an agent_message row addressed to a room or a person.
    (
        "message thread",
        "agent_message",
        &["group_id", "to_bot"],
    ),
];

/// A concern's state names, as one vocabulary.
///
/// Two enums that both carry every state of a concern are two vocabularies
/// for the same thing. `CardStatus` is the column view of `TaskState`, so it
/// does not carry the terminal and queue states of the state machine and is
/// not a second vocabulary.
pub const CONCERN_VOCABULARIES: &[(&str, &[&str])] = &[
    // The board's columns.
    ("kanban board", &["backlog", "inprogress", "review", "done"]),
    // A bot's lifecycle.
    ("bot profile", &["active", "sleeping", "archived"]),
];

/// One declared field of one table in the schema.
fn schema_field(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("DEFINE FIELD IF NOT EXISTS ")?;
    let (field, rest) = rest.split_once(" ON TABLE ")?;
    let (table, _) = rest.split_once(' ')?;
    Some((table.to_string(), field.to_string()))
}

/// The tables the schema declares, and the fields each of them declares.
pub fn schema_tables(path: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut tables: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let Ok(contents) = std::fs::read_to_string(path) else {
        return tables;
    };
    for line in contents.lines() {
        if let Some((table, field)) = schema_field(line) {
            tables.entry(table).or_default().insert(field);
        }
    }
    tables
}

/// Normalize a state name so `InProgress`, `in_progress` and `in-progress`
/// compare equal.
fn state_key(raw: &str) -> String {
    raw.chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Remove `#[...]` attributes from an enum variant, so `#[default] Active`
/// yields `Active` rather than a name that never matches a state.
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

/// The variants declared inside one enum body.
fn enum_variants(body: &str) -> BTreeSet<String> {
    let mut variants = BTreeSet::new();
    for part in body.split(',') {
        let cleaned = strip_attributes(part);
        let name = cleaned
            .trim()
            .split([' ', '{', '(', ':'])
            .next()
            .unwrap_or_default();
        if !name.is_empty() && name.chars().all(|character| character.is_alphanumeric()) {
            variants.insert(state_key(name));
        }
    }
    variants
}

/// The enums in the tree, and the state names each of them declares.
pub fn enum_vocabulary(root: &Path) -> BTreeMap<String, BTreeSet<String>> {
    let mut enums: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for member in tree_crates(root) {
        let member_root = root.join(&member.member_path);
        for entry in walkdir::WalkDir::new(&member_root)
            .into_iter()
            .filter_map(Result::ok)
        {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("rs") {
                continue;
            }
            let contents = match std::fs::read_to_string(path) {
                Ok(contents) => contents,
                Err(_) => continue,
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

/// The G18 findings: a table other than the concern's own that holds the
/// concern's data.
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

/// The G19 findings: a concern whose states are declared by more than one enum.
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

/// The recorded G18 baseline: the second stores the tree still has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreBaseline {
    #[serde(default)]
    pub findings: Vec<String>,
}

/// The recorded G19 baseline: the second vocabularies the tree still has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabularyOfStoresBaseline {
    #[serde(default)]
    pub findings: Vec<String>,
}

/// The G18 violations the baseline does not record.
pub fn concern_store_new_findings(baseline: &StoreBaseline, current: &[String]) -> Vec<String> {
    current
        .iter()
        .filter(|finding| !baseline.findings.contains(finding))
        .cloned()
        .collect()
}

/// The G19 violations the baseline does not record.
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

    // -- G18 / G19 --------------------------------------------------------

    #[test]
    fn the_marker_fields_name_exactly_one_table_per_concern() {
        let tables = schema_tables(&crate::repo_root().join(SCHEMA_MANIFEST));
        // The markers are the fields a concern's store cannot do without.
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
