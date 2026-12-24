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
use crate::gates::{DependencySpec, Member, WorkspaceDependency};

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

/// # Errors
///
/// Returns an error when the matrix file cannot be read or parsed.
pub fn load_matrix(path: &Path) -> Result<ExternalMatrix, BoundaryError> {
    let contents = std::fs::read_to_string(path)
        .map_err(|error| BoundaryError::Io(path.display().to_string(), error.to_string()))?;
    parse_matrix(&contents, &path.display().to_string())
}

/// # Errors
///
/// Returns an error when the TOML contents are not a valid external boundary
/// matrix.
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

/// Resolve the real package name of one member dependency.
///
/// A member either records the rename itself (`boa = { package = "boa_engine" }`)
/// or inherits the workspace entry (`boa.workspace = true`), in which case the
/// rename lives in `[workspace.dependencies]` and only the workspace map knows
/// it. Duplicate package names among members are not special-cased: the matrix
/// names packages, so two members sharing one package name are deliberately
/// indistinguishable to this gate.
fn package_name(
    key: &str,
    spec: &DependencySpec,
    workspace: &BTreeMap<String, WorkspaceDependency>,
) -> String {
    if let Some(package) = &spec.package {
        return package.clone();
    }
    if spec.workspace {
        if let Some(package) = workspace.get(key).and_then(|entry| entry.package.clone()) {
            return package;
        }
    }
    key.to_string()
}

/// Every member that declares a governed external dependency outside its
/// `allowed_in` list.
///
/// The dependency is matched by package name, so a `package = ...` rename
/// cannot slip past the matrix, whether the rename is written on the dependency
/// itself or on its `[workspace.dependencies]` entry. A dependency declared in
/// several sections of one manifest is still one violation, because a member is
/// either allowed to use the external crate or it is not.
#[must_use]
pub fn findings(
    matrix: &ExternalMatrix,
    members: &[Member],
    workspace: &BTreeMap<String, WorkspaceDependency>,
) -> Vec<ExternalViolation> {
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
                .any(|(_, key, spec)| package_name(&key, &spec, workspace) == *external);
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

/// Problems with the matrix itself, before it is matched against any member.
///
/// An empty matrix or member list makes the gate vacuous, a governed crate that
/// no member declares can never produce a finding, and an `allowed_in` entry
/// that is not a member silently allows nothing.
#[must_use]
pub fn declaration_findings(
    matrix: &ExternalMatrix,
    members: &[Member],
    workspace: &BTreeMap<String, WorkspaceDependency>,
) -> Vec<String> {
    let mut found = Vec::new();
    if matrix.crates.is_empty() {
        found.push("the external boundary matrix governs no crates".to_string());
    }
    if members.is_empty() {
        found.push("no workspace crates were discovered".to_string());
    }
    let member_names = members
        .iter()
        .map(|member| member.package.as_str())
        .collect::<BTreeSet<_>>();
    for (external, boundary) in &matrix.crates {
        let declared = members.iter().any(|member| {
            member
                .manifest
                .all_dependencies()
                .into_iter()
                .any(|(_, key, spec)| package_name(&key, &spec, workspace) == *external)
        });
        if !declared {
            found.push(format!(
                "the matrix governs `{external}`, but no workspace crate declares it"
            ));
        }
        for allowed in &boundary.allowed_in {
            if !member_names.contains(allowed.as_str()) {
                found.push(format!(
                    "the matrix allows `{external}` in `{allowed}`, which is not a workspace crate"
                ));
            }
        }
    }
    found.sort();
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
            path: format!("crates/{name}"),
            manifest,
        }
    }

    fn no_workspace() -> BTreeMap<String, WorkspaceDependency> {
        BTreeMap::new()
    }

    fn boa_matrix() -> ExternalMatrix {
        parse_matrix(
            "[crates.boa_engine]\nallowed_in = [\"phoenix-code-mode\"]\n",
            "test",
        )
        .expect("the matrix parses")
    }

    #[test]
    fn a_dependency_outside_its_allowed_crates_is_a_finding() {
        let matrix = boa_matrix();
        let members = vec![
            member("phoenix-code-mode", &["boa_engine"]),
            member("phoenix-tools", &["boa_engine"]),
        ];
        let found = findings(&matrix, &members, &no_workspace());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].external, "boa_engine");
        assert_eq!(found[0].crate_name, "phoenix-tools");
    }

    #[test]
    fn an_allowed_dependency_is_not_a_finding() {
        let matrix = boa_matrix();
        let members = vec![member("phoenix-code-mode", &["boa_engine"])];
        assert_eq!(
            findings(&matrix, &members, &no_workspace()),
            Vec::<ExternalViolation>::new()
        );
    }

    #[test]
    fn a_renamed_dependency_is_governed_by_its_package_name() {
        let matrix = boa_matrix();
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
            path: "crates/plugins/tools/phoenix-tools".to_string(),
            manifest,
        }];
        let found = findings(&matrix, &members, &no_workspace());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].external, "boa_engine");
        assert_eq!(found[0].crate_name, "phoenix-tools");
    }

    #[test]
    fn a_workspace_level_rename_is_governed_by_its_package_name() {
        let matrix = boa_matrix();
        let workspace = BTreeMap::from([(
            "boa".to_string(),
            WorkspaceDependency {
                package: Some("boa_engine".to_string()),
                ..WorkspaceDependency::default()
            },
        )]);
        let mut manifest = MemberManifest {
            package: "phoenix-tools".to_string(),
            ..MemberManifest::default()
        };
        manifest.dependencies.insert(
            "boa".to_string(),
            DependencySpec {
                workspace: true,
                ..DependencySpec::default()
            },
        );
        let members = vec![Member {
            package: "phoenix-tools".to_string(),
            path: "crates/plugins/tools/phoenix-tools".to_string(),
            manifest,
        }];
        let found = findings(&matrix, &members, &workspace);
        assert_eq!(found.len(), 1, "a workspace rename must not escape");
        assert_eq!(found[0].external, "boa_engine");
        assert_eq!(found[0].crate_name, "phoenix-tools");
    }

    #[test]
    fn a_dependency_in_two_sections_is_one_finding() {
        let matrix = boa_matrix();
        let spec = DependencySpec {
            workspace: true,
            ..DependencySpec::default()
        };
        let mut manifest = MemberManifest {
            package: "phoenix-tools".to_string(),
            ..MemberManifest::default()
        };
        manifest
            .dependencies
            .insert("boa_engine".to_string(), spec.clone());
        manifest
            .dev_dependencies
            .insert("boa_engine".to_string(), spec);
        let members = vec![Member {
            package: "phoenix-tools".to_string(),
            path: "crates/plugins/tools/phoenix-tools".to_string(),
            manifest,
        }];
        assert_eq!(findings(&matrix, &members, &no_workspace()).len(), 1);
    }

    #[test]
    fn a_matrix_key_no_member_declares_is_a_finding() {
        let matrix = parse_matrix(
            "[crates.boa_engin]\nallowed_in = [\"phoenix-code-mode\"]\n",
            "test",
        )
        .expect("the matrix parses");
        let members = vec![member("phoenix-code-mode", &["boa_engine"])];
        let found = declaration_findings(&matrix, &members, &no_workspace());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("boa_engin"), "{found:?}");
    }

    #[test]
    fn an_allowed_in_entry_must_be_a_real_member() {
        let matrix = parse_matrix(
            "[crates.boa_engine]\nallowed_in = [\"phoenix-code-mode\", \"phoenix-typo\"]\n",
            "test",
        )
        .expect("the matrix parses");
        let members = vec![member("phoenix-code-mode", &["boa_engine"])];
        let found = declaration_findings(&matrix, &members, &no_workspace());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("phoenix-typo"), "{found:?}");
    }

    #[test]
    fn an_empty_matrix_or_member_list_is_a_finding() {
        let empty = ExternalMatrix::default();
        let members = vec![member("phoenix-code-mode", &["boa_engine"])];
        let found = declaration_findings(&empty, &members, &no_workspace());
        assert_eq!(found.len(), 1, "{found:?}");

        let matrix = boa_matrix();
        let found = declaration_findings(&matrix, &[], &no_workspace());
        assert!(found
            .iter()
            .any(|finding| finding.contains("no workspace crates")));
    }

    #[test]
    fn a_declared_and_allowed_matrix_is_clean() {
        let matrix = boa_matrix();
        let members = vec![member("phoenix-code-mode", &["boa_engine"])];
        assert_eq!(
            declaration_findings(&matrix, &members, &no_workspace()),
            Vec::<String>::new()
        );
    }
}
