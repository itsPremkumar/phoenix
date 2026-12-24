use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BoundaryMatrix {
    pub crates: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub crate_name: String,
    pub dependency: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} may not depend on {}",
            self.crate_name, self.dependency
        )
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BoundaryError {
    #[error("could not read {0}: {1}")]
    Io(String, String),
    #[error("could not parse {0}: {1}")]
    Parse(String, String),
}

/// # Errors
///
/// Returns an error when the matrix file cannot be read or parsed.
pub fn load_matrix(path: &Path) -> Result<BoundaryMatrix, BoundaryError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| BoundaryError::Io(path.display().to_string(), error.to_string()))?;
    parse_matrix(&contents, &path.display().to_string())
}

/// # Errors
///
/// Returns an error when the TOML contents are not a valid boundary matrix.
pub fn parse_matrix(contents: &str, label: &str) -> Result<BoundaryMatrix, BoundaryError> {
    #[derive(Deserialize)]
    struct Raw {
        crates: BTreeMap<String, RawCrate>,
    }
    #[derive(Deserialize)]
    struct RawCrate {
        #[serde(default)]
        depends_on: Vec<String>,
    }
    let raw: Raw = toml::from_str(contents)
        .map_err(|error| BoundaryError::Parse(label.to_string(), error.to_string()))?;
    Ok(BoundaryMatrix {
        crates: raw
            .crates
            .into_iter()
            .map(|(name, crate_data)| (name, crate_data.depends_on.into_iter().collect()))
            .collect(),
    })
}

/// # Errors
///
/// Returns an error when a workspace member manifest cannot be read or parsed.
pub fn workspace_edges(
    crates_dir: &Path,
    workspace_manifest: &Path,
) -> Result<BTreeMap<String, BTreeSet<String>>, BoundaryError> {
    #[derive(Deserialize)]
    struct Manifest {
        package: Package,
        #[serde(default)]
        dependencies: BTreeMap<String, Dependency>,
    }
    #[derive(Deserialize)]
    struct Package {
        name: String,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Dependency {
        Simple(String),
        Detailed {
            #[serde(default)]
            path: Option<String>,
            #[serde(default)]
            package: Option<String>,
            #[serde(default)]
            workspace: Option<bool>,
        },
    }

    impl Dependency {
        fn package_name(&self) -> Option<String> {
            match self {
                Dependency::Simple(_version) => None,
                Dependency::Detailed { package, .. } => package.clone(),
            }
        }

        fn inherits_workspace(&self) -> bool {
            matches!(
                self,
                Dependency::Detailed {
                    workspace: Some(true),
                    ..
                }
            )
        }

        fn has_direct_path(&self) -> bool {
            matches!(self, Dependency::Detailed { path: Some(_), .. })
        }
    }

    let workspace_dependencies = workspace_path_dependencies(workspace_manifest)?;

    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for manifest_path in manifests_under(crates_dir)? {
        let contents = std::fs::read_to_string(&manifest_path).map_err(|error| {
            BoundaryError::Io(manifest_path.display().to_string(), error.to_string())
        })?;
        let manifest: Manifest = toml::from_str(&contents).map_err(|error| {
            BoundaryError::Parse(manifest_path.display().to_string(), error.to_string())
        })?;
        let mut set = BTreeSet::new();
        for (key, dependency) in &manifest.dependencies {
            let name = dependency
                .package_name()
                .or_else(|| workspace_dependencies.get(key).cloned())
                .unwrap_or_else(|| key.clone());
            let is_workspace_edge = dependency.has_direct_path()
                || (dependency.inherits_workspace() && workspace_dependencies.contains_key(key));
            if !is_workspace_edge {
                continue;
            }
            set.insert(name);
        }
        edges.insert(manifest.package.name, set);
    }
    Ok(edges)
}

/// Every crate `Cargo.toml` under `crates_dir`, recursively, in sorted order.
///
/// Crates live at varying depths (`crates/kernel/<crate>`,
/// `crates/plugins/<zone>/<crate>`), so discovery cannot stop at the immediate
/// children of `crates_dir`. Build output, version control metadata, hidden
/// directories and vendored third-party sources never hold workspace crates
/// and are pruned before descending.
///
/// The root is exempt from pruning: it is an explicit input, and a dot-named
/// root (`.crates`, say) would otherwise yield an empty scan.
fn manifests_under(crates_dir: &Path) -> Result<Vec<std::path::PathBuf>, BoundaryError> {
    let mut manifests = Vec::new();
    for entry in walkdir::WalkDir::new(crates_dir)
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || !is_skipped(entry.path()))
    {
        let entry = entry.map_err(|error| {
            BoundaryError::Io(crates_dir.display().to_string(), error.to_string())
        })?;
        if entry.file_type().is_file() && entry.file_name() == "Cargo.toml" {
            manifests.push(entry.into_path());
        }
    }
    manifests.sort();
    Ok(manifests)
}

/// Whether a path is build output, version control metadata, a hidden
/// directory or vendored sources, judged by its file name alone.
fn is_skipped(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name == "target" || name == "vendor" || name == ".git" || name.starts_with('.')
        })
}

fn workspace_path_dependencies(
    workspace_manifest: &Path,
) -> Result<BTreeMap<String, String>, BoundaryError> {
    #[derive(Deserialize, Default)]
    struct Workspace {
        #[serde(default)]
        workspace: WorkspaceSection,
    }
    #[derive(Deserialize, Default)]
    struct WorkspaceSection {
        #[serde(default)]
        dependencies: BTreeMap<String, WorkspaceDependency>,
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum WorkspaceDependency {
        Simple(String),
        Detailed {
            #[serde(default)]
            path: Option<String>,
            #[serde(default)]
            package: Option<String>,
        },
    }

    let contents = std::fs::read_to_string(workspace_manifest).map_err(|error| {
        BoundaryError::Io(workspace_manifest.display().to_string(), error.to_string())
    })?;
    let workspace: Workspace = toml::from_str(&contents).map_err(|error| {
        BoundaryError::Parse(workspace_manifest.display().to_string(), error.to_string())
    })?;
    let mut names = BTreeMap::new();
    for (key, dependency) in &workspace.workspace.dependencies {
        let (is_path, package) = match dependency {
            WorkspaceDependency::Simple(_version) => (false, None),
            WorkspaceDependency::Detailed { path, package } => (path.is_some(), package.clone()),
        };
        if is_path {
            names.insert(key.clone(), package.unwrap_or_else(|| key.clone()));
        }
    }
    Ok(names)
}

#[must_use]
pub fn violations(
    matrix: &BoundaryMatrix,
    edges: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<Violation> {
    let mut found = Vec::new();
    for (crate_name, dependencies) in edges {
        let Some(allowed) = matrix.crates.get(crate_name) else {
            continue;
        };
        for dependency in dependencies {
            if !allowed.contains(dependency) {
                found.push(Violation {
                    crate_name: crate_name.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
    }
    found.sort_by(|left, right| {
        left.crate_name
            .cmp(&right.crate_name)
            .then_with(|| left.dependency.cmp(&right.dependency))
    });
    found
}

#[must_use]
pub fn undeclared_crates(
    matrix: &BoundaryMatrix,
    edges: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<String> {
    edges
        .keys()
        .filter(|name| !matrix.crates.contains_key(*name))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matrix_parses_from_toml() {
        let matrix = parse_matrix(
            "[crates.phoenix-core]\ndepends_on = []\n\n[crates.phoenix-agent]\ndepends_on = [\"phoenix-core\"]\n",
            "test",
        )
        .unwrap();
        assert_eq!(matrix.crates.len(), 2);
        assert!(matrix.crates["phoenix-agent"].contains("phoenix-core"));
    }

    #[test]
    fn an_undeclared_edge_is_a_violation() {
        let matrix = parse_matrix(
            "[crates.phoenix-core]\ndepends_on = []\n\n[crates.phoenix-agent]\ndepends_on = [\"phoenix-core\"]\n",
            "test",
        )
        .unwrap();
        let mut edges = BTreeMap::new();
        edges.insert(
            "phoenix-agent".to_string(),
            BTreeSet::from(["phoenix-core".to_string(), "phoenix-api".to_string()]),
        );
        let found = violations(&matrix, &edges);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dependency, "phoenix-api");
    }

    #[test]
    fn a_declared_edge_is_not_a_violation() {
        let matrix = parse_matrix(
            "[crates.phoenix-core]\ndepends_on = []\n\n[crates.phoenix-agent]\ndepends_on = [\"phoenix-core\"]\n",
            "test",
        )
        .unwrap();
        let mut edges = BTreeMap::new();
        edges.insert(
            "phoenix-agent".to_string(),
            BTreeSet::from(["phoenix-core".to_string()]),
        );
        assert_eq!(violations(&matrix, &edges), Vec::<Violation>::new());
    }

    #[test]
    fn nested_crate_manifests_are_read() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let alpha = root.path().join("crates/kernel/alpha");
        let beta = root.path().join("crates/plugins/beta");
        std::fs::create_dir_all(&alpha).expect("alpha directory");
        std::fs::create_dir_all(&beta).expect("beta directory");
        std::fs::write(
            alpha.join("Cargo.toml"),
            "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\n\n[dependencies]\nbeta = { path = \"../../plugins/beta\" }\n",
        )
        .expect("alpha manifest");
        std::fs::write(
            beta.join("Cargo.toml"),
            "[package]\nname = \"beta\"\nversion = \"0.1.0\"\n",
        )
        .expect("beta manifest");
        let workspace = root.path().join("Cargo.toml");
        std::fs::write(&workspace, "[workspace]\nmembers = []\n").expect("workspace manifest");

        let edges = workspace_edges(&root.path().join("crates"), &workspace)
            .expect("the nested manifests are readable");
        assert_eq!(
            edges.keys().cloned().collect::<Vec<_>>(),
            vec!["alpha".to_string(), "beta".to_string()]
        );
        assert!(edges
            .get("alpha")
            .is_some_and(|dependencies| dependencies.contains("beta")));
    }

    #[test]
    fn a_target_directory_is_not_a_crate() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let real = root.path().join("crates/kernel/real");
        let generated = root.path().join("crates/target/debug/generated");
        std::fs::create_dir_all(&real).expect("real directory");
        std::fs::create_dir_all(&generated).expect("generated directory");
        std::fs::write(
            real.join("Cargo.toml"),
            "[package]\nname = \"real\"\nversion = \"0.1.0\"\n",
        )
        .expect("real manifest");
        std::fs::write(
            generated.join("Cargo.toml"),
            "[package]\nname = \"generated\"\nversion = \"0.1.0\"\n",
        )
        .expect("generated manifest");
        let workspace = root.path().join("Cargo.toml");
        std::fs::write(&workspace, "[workspace]\nmembers = []\n").expect("workspace manifest");

        let edges = workspace_edges(&root.path().join("crates"), &workspace)
            .expect("the nested manifests are readable");
        assert_eq!(
            edges.keys().cloned().collect::<Vec<_>>(),
            vec!["real".to_string()]
        );
    }

    #[test]
    fn a_dot_named_root_is_still_scanned() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let crates = root.path().join(".crates");
        let nested = crates.join("kernel/alpha");
        std::fs::create_dir_all(&nested).expect("nested directory");
        std::fs::write(
            nested.join("Cargo.toml"),
            "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\n",
        )
        .expect("alpha manifest");
        let workspace = root.path().join("Cargo.toml");
        std::fs::write(&workspace, "[workspace]\nmembers = []\n").expect("workspace manifest");

        let edges = workspace_edges(&crates, &workspace).expect("the root itself is not pruned");
        assert!(edges.contains_key("alpha"), "the root must not be filtered");
    }

    #[test]
    fn a_vendor_directory_is_not_a_crate() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let real = root.path().join("crates/kernel/real");
        let vendored = root.path().join("crates/kernel/real/vendor/dependency");
        std::fs::create_dir_all(&real).expect("real directory");
        std::fs::create_dir_all(&vendored).expect("vendored directory");
        std::fs::write(
            real.join("Cargo.toml"),
            "[package]\nname = \"real\"\nversion = \"0.1.0\"\n\n[dependencies]\ndependency = { path = \"vendor/dependency\" }\n",
        )
        .expect("real manifest");
        std::fs::write(
            vendored.join("Cargo.toml"),
            "[package]\nname = \"dependency\"\nversion = \"0.1.0\"\n",
        )
        .expect("vendored manifest");
        let workspace = root.path().join("Cargo.toml");
        std::fs::write(&workspace, "[workspace]\nmembers = []\n").expect("workspace manifest");

        let edges = workspace_edges(&root.path().join("crates"), &workspace)
            .expect("the nested manifests are readable");
        assert_eq!(
            edges.keys().cloned().collect::<Vec<_>>(),
            vec!["real".to_string()]
        );
        assert!(
            edges["real"].contains("dependency"),
            "the path edge survives"
        );
    }
}
