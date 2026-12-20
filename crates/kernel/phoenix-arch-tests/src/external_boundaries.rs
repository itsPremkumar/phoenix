//! External-crate boundaries.
//!
//! `external_boundaries.toml` maps an external crate to the workspace crates
//! that may depend on it. The matrix is the single source of truth: this
//! module has no crate-specific logic, so governing a new external crate is a
//! one-line diff a reviewer can read.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::boundaries::BoundaryError;
use crate::gates::Member;

/// The workspace crates allowed to depend on one external crate.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExternalBoundary {
    #[serde(default)]
    pub allowed_in: BTreeSet<String>,
}

/// Every governed external crate, keyed by its package name.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExternalMatrix {
    pub crates: BTreeMap<String, ExternalBoundary>,
}

/// A workspace crate that depends on an external crate it is not allowed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalViolation {
    pub external: String,
    pub crate_name: String,
}

impl std::fmt::Display for ExternalViolation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} may not depend on {}",
            self.crate_name, self.external
        )
    }
}

pub fn load_matrix(path: &Path) -> Result<ExternalMatrix, BoundaryError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| BoundaryError::Io(path.display().to_string(), error.to_string()))?;
    parse_matrix(&contents, &path.display().to_string())
}

pub fn parse_matrix(contents: &str, label: &str) -> Result<ExternalMatrix, BoundaryError> {
    #[derive(Deserialize)]
    struct Raw {
        crates: BTreeMap<String, RawCrate>,
    }
    #[derive(Deserialize)]
    struct RawCrate {
        #[serde(default)]
        allowed_in: Vec<String>,
    }
    let raw: Raw = toml::from_str(contents)
        .map_err(|error| BoundaryError::Parse(label.to_string(), error.to_string()))?;
    Ok(ExternalMatrix {
        crates: raw
            .crates
            .into_iter()
            .map(|(name, crate_data)| {
                (
                    name,
                    ExternalBoundary {
                        allowed_in: crate_data.allowed_in.into_iter().collect(),
                    },
                )
            })
            .collect(),
    })
}

/// Every member that declares a governed external dependency outside its
/// `allowed_in` list. The dependency is matched by package name, so a
/// `package = ...` rename cannot slip past the matrix.
pub fn findings(matrix: &ExternalMatrix, members: &[Member]) -> Vec<ExternalViolation> {
    let mut found = Vec::new();
    for (external, boundary) in &matrix.crates {
        for member in members {
            if boundary.allowed_in.contains(&member.package) {
                continue;
            }
            let declares = member
                .manifest
                .all_dependencies()
                .into_iter()
                .any(|(_, key, spec)| spec.package_name(&key) == *external);
            if declares {
                found.push(ExternalViolation {
                    external: external.clone(),
                    crate_name: member.package.clone(),
                });
            }
        }
    }
    found.sort_by(|left, right| {
        left.external
            .cmp(&right.external)
            .then_with(|| left.crate_name.cmp(&right.crate_name))
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::{DependencySpec, MemberManifest};

    fn member(name: &str, dependencies: &[&str]) -> Member {
        let manifest = MemberManifest {
            package: name.to_string(),
            dependencies: dependencies
                .iter()
                .map(|dependency| {
                    (
                        (*dependency).to_string(),
                        DependencySpec {
                            workspace: true,
                            ..DependencySpec::default()
                        },
                    )
                })
                .collect(),
            ..MemberManifest::default()
        };
        Member {
            package: name.to_string(),
            member_path: format!("crates/{name}"),
            manifest,
        }
    }

    #[test]
    fn a_dependency_outside_its_allowed_crates_is_a_finding() {
        let matrix = parse_matrix(
            "[crates.boa_engine]\nallowed_in = [\"phoenix-code-mode\"]\n",
            "test",
        )
        .expect("the matrix parses");
        let members = vec![
            member("phoenix-code-mode", &["boa_engine"]),
            member("phoenix-tools", &["boa_engine"]),
        ];
        let found = findings(&matrix, &members);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].external, "boa_engine");
        assert_eq!(found[0].crate_name, "phoenix-tools");
    }

    #[test]
    fn an_allowed_dependency_is_not_a_finding() {
        let matrix = parse_matrix(
            "[crates.boa_engine]\nallowed_in = [\"phoenix-code-mode\"]\n",
            "test",
        )
        .expect("the matrix parses");
        let members = vec![member("phoenix-code-mode", &["boa_engine"])];
        assert!(findings(&matrix, &members).is_empty());
    }

    #[test]
    fn a_renamed_dependency_is_governed_by_its_package_name() {
        let matrix = parse_matrix(
            "[crates.boa_engine]\nallowed_in = [\"phoenix-code-mode\"]\n",
            "test",
        )
        .expect("the matrix parses");
        let mut manifest = MemberManifest {
            package: "phoenix-tools".to_string(),
            ..MemberManifest::default()
        };
        manifest.dependencies.insert(
            "boa".to_string(),
            DependencySpec {
                package: Some("boa_engine".to_string()),
                workspace: true,
                ..DependencySpec::default()
            },
        );
        let members = vec![Member {
            package: "phoenix-tools".to_string(),
            member_path: "crates/plugins/tools/phoenix-tools".to_string(),
            manifest,
        }];
        let found = findings(&matrix, &members);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].external, "boa_engine");
        assert_eq!(found[0].crate_name, "phoenix-tools");
    }
}
