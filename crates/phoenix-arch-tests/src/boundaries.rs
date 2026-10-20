//! The dependency boundary matrix.
//!
//! A workspace with thirty crates and no declared boundaries will drift into a ball of
//! mud one `use` statement at a time. The matrix says which crate may depend on which,
//! and the gate fails when reality and the declaration disagree.
//!
//! The matrix is a *ratchet*. It starts as a record of what the workspace actually does
//! and is then tightened. A new edge needs the declaration to change, which puts the
//! decision in a diff where a reviewer can see it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// A declared boundary matrix.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BoundaryMatrix {
    /// The crates in the matrix, and the crates each one is allowed to depend on.
    pub crates: BTreeMap<String, BTreeSet<String>>,
}

/// A dependency edge the matrix does not allow.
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

/// Load a boundary matrix from a TOML file.
pub fn load_matrix(path: &Path) -> Result<BoundaryMatrix, BoundaryError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| BoundaryError::Io(path.display().to_string(), error.to_string()))?;
    parse_matrix(&contents, &path.display().to_string())
}

/// Parse a boundary matrix from TOML text.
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

/// The workspace dependency edges, read from the crates' own manifests.
///
/// Only path dependencies are considered. A registry dependency is not part of the
/// workspace and cannot violate a workspace boundary.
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
    /// A dependency is either a bare version string or a table.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Dependency {
        Simple(#[allow(dead_code)] String),
        Detailed {
            #[serde(default)]
            path: Option<String>,
            /// The real package name when the dependency is renamed.
            #[serde(default)]
            package: Option<String>,
            /// The dependency is inherited from `[workspace.dependencies]`.
            #[serde(default)]
            workspace: Option<bool>,
        },
    }

    impl Dependency {
        /// The real package name of the dependency, when the manifest renames it.
        fn package_name(&self) -> Option<String> {
            match self {
                Dependency::Simple(_) => None,
                Dependency::Detailed { package, .. } => package.clone(),
            }
        }

        /// Whether this dependency inherits from the workspace.
        fn inherits_workspace(&self) -> bool {
            matches!(
                self,
                Dependency::Detailed {
                    workspace: Some(true),
                    ..
                }
            )
        }

        /// Whether this dependency points at a path directly.
        fn has_direct_path(&self) -> bool {
            matches!(self, Dependency::Detailed { path: Some(_), .. })
        }
    }

    // A dependency is a workspace edge when it names a path, either directly or by
    // inheriting from `[workspace.dependencies]`, where the path is declared.
    let workspace_dependencies = workspace_path_dependencies(&workspace_manifest)?;

    let mut edges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let entries = std::fs::read_dir(crates_dir)
        .map_err(|error| BoundaryError::Io(crates_dir.display().to_string(), error.to_string()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("Cargo.toml");
        if !manifest_path.is_file() {
            continue;
        }
        let contents = std::fs::read_to_string(&manifest_path)
            .map_err(|error| BoundaryError::Io(manifest_path.display().to_string(), error.to_string()))?;
        let manifest: Manifest = toml::from_str(&contents).map_err(|error| {
            BoundaryError::Parse(manifest_path.display().to_string(), error.to_string())
        })?;
        let mut set = BTreeSet::new();
        for (key, dependency) in &manifest.dependencies {
            // A renamed dependency is declared under an alias. The real package name
            // comes from the crate's own `package` key, or from the workspace entry it
            // inherits.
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

/// The workspace-level dependencies that point at a path.
///
/// A crate that inherits a dependency from the workspace does not repeat the path, so
/// the path has to be resolved from the workspace manifest.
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
        Simple(#[allow(dead_code)] String),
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
            WorkspaceDependency::Simple(_) => (false, None),
            WorkspaceDependency::Detailed { path, package } => {
                (path.is_some(), package.clone())
            }
        };
        if is_path {
            names.insert(key.clone(), package.unwrap_or_else(|| key.clone()));
        }
    }
    Ok(names)
}

/// The edges the matrix does not allow.
pub fn violations(
    matrix: &BoundaryMatrix,
    edges: &BTreeMap<String, BTreeSet<String>>,
) -> Vec<Violation> {
    let mut found = Vec::new();
    for (crate_name, dependencies) in edges {
        let Some(allowed) = matrix.crates.get(crate_name) else {
            // A crate that is not in the matrix is not declared yet. That is a warning
            // for the maintainer, not a violation: adding a crate and declaring its
            // edges is one step, and the step before that must still build.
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

/// The crates in the workspace that the matrix does not declare.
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
        assert!(violations(&matrix, &edges).is_empty());
    }
}
