//! The affected-area planner.
//!
//! The planner answers one question: *which packages can this change break?* It is the
//! fast half of CI. Two properties matter more than speed:
//!
//! * **An unclassified path fails.** A path the planner does not understand is not
//!   "probably harmless" — it is unknown, and unknown is where regressions hide.
//! * **A global path widens to everything.** A change to the workspace manifest or to
//!   the toolchain can break any package, so the plan becomes the whole workspace.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Where a change came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A workspace manifest change. Anything can be affected.
    Global,
    /// A path inside a package.
    Package,
    /// A path the planner does not own.
    Unclassified,
}

/// The plan for one change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AffectedPlan {
    /// The packages to test.
    pub packages: BTreeSet<String>,
    /// The paths the planner could not classify.
    pub unclassified: BTreeSet<String>,
    /// Whether the plan widened to the whole workspace.
    pub exhaustive: bool,
    /// Why the plan is what it is.
    pub reasons: Vec<String>,
}

impl AffectedPlan {
    /// Whether the plan is safe to run as-is.
    pub fn is_actionable(&self) -> bool {
        self.unclassified.is_empty()
    }
}

/// The classifier.
#[derive(Debug, Clone)]
pub struct Planner {
    /// The package names in the workspace.
    pub packages: BTreeSet<String>,
    /// The extra packages a change to a package pulls in.
    pub dependents: BTreeMap<String, BTreeSet<String>>,
    /// The path prefixes that are not code changes.
    pub ignored_prefixes: Vec<String>,
    /// The path prefixes that map to a package.
    pub package_prefixes: Vec<String>,
}

impl Default for Planner {
    fn default() -> Self {
        Self {
            packages: BTreeSet::new(),
            dependents: BTreeMap::new(),
            ignored_prefixes: vec![
                "docs/".to_string(),
                ".git/".to_string(),
                ".github/".to_string(),
                "examples/".to_string(),
                "target/".to_string(),
            ],
            package_prefixes: vec![
                "crates/".to_string(),
                "apps/".to_string(),
                "services/".to_string(),
            ],
        }
    }
}

/// Where a path sits.
pub fn classify_path(planner: &Planner, path: &str) -> Origin {
    let normalized = path.replace('\\', "/");
    let path = normalized.as_str();
    if planner
        .ignored_prefixes
        .iter()
        .any(|prefix| path.starts_with(prefix))
    {
        return Origin::Unclassified;
    }
    // A workspace manifest change affects everything.
    if path == "Cargo.toml" || path == "Cargo.lock" || path == "rust-toolchain.toml" {
        return Origin::Global;
    }
    if path.starts_with(".cargo/") {
        return Origin::Global;
    }
    if package_for_path(planner, path).is_some() {
        return Origin::Package;
    }
    Origin::Unclassified
}

/// The package a path belongs to.
pub fn package_for_path(planner: &Planner, path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let path = normalized.as_str();
    for prefix in &planner.package_prefixes {
        if let Some(rest) = path.strip_prefix(prefix) {
            for segment in rest.split('/') {
                if segment == "src"
                    || segment == "tests"
                    || segment == "benches"
                    || segment == "examples"
                    || segment == "Cargo.toml"
                {
                    break;
                }
                let candidate = format!("phoenix-{segment}");
                if planner.packages.contains(&candidate) {
                    return Some(candidate);
                }
                if planner.packages.contains(segment) {
                    return Some(segment.to_string());
                }
            }
        }
    }
    None
}

/// Plan a change.
pub fn plan(planner: &Planner, paths: &[String]) -> AffectedPlan {
    let mut result = AffectedPlan::default();
    for path in paths {
        match classify_path(planner, path) {
            Origin::Global => {
                result.exhaustive = true;
                result
                    .reasons
                    .push(format!("`{path}` can affect every package"));
            }
            Origin::Package => {
                if let Some(package) = package_for_path(planner, path) {
                    result.packages.insert(package);
                } else {
                    result.unclassified.insert(path.clone());
                }
            }
            Origin::Unclassified => {
                // Ignored documentation and workflow paths are not a failure. A path
                // that is neither documentation nor understood is.
                let ignored = planner
                    .ignored_prefixes
                    .iter()
                    .any(|prefix| path.starts_with(prefix));
                if !ignored {
                    result.unclassified.insert(path.clone());
                }
            }
        }
    }

    // Pull in the dependents of everything selected.
    let mut expanded = result.packages.clone();
    for package in &result.packages {
        if let Some(dependents) = planner.dependents.get(package) {
            expanded.extend(dependents.iter().cloned());
        }
    }
    result.packages = expanded;

    if result.exhaustive {
        result.packages = planner.packages.clone();
        result
            .reasons
            .push("the plan widened to the whole workspace".to_string());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planner() -> Planner {
        let mut planner = Planner::default();
        planner.packages.extend([
            "phoenix-core".to_string(),
            "phoenix-tools".to_string(),
            "phoenix-agent".to_string(),
        ]);
        planner.dependents.insert(
            "phoenix-core".to_string(),
            BTreeSet::from(["phoenix-tools".to_string(), "phoenix-agent".to_string()]),
        );
        planner
    }

    #[test]
    fn a_change_inside_a_crate_selects_that_crate_and_its_dependents() {
        let plan = plan(
            &planner(),
            &["crates/kernel/phoenix-core/src/lib.rs".to_string()],
        );
        assert!(plan.packages.contains("phoenix-core"));
        assert!(plan.packages.contains("phoenix-tools"));
        assert!(plan.packages.contains("phoenix-agent"));
        assert!(plan.is_actionable());
    }

    #[test]
    fn a_workspace_manifest_change_widens_to_everything() {
        let plan = plan(&planner(), &["Cargo.toml".to_string()]);
        assert!(plan.exhaustive);
        assert_eq!(plan.packages.len(), 3);
        assert!(plan.is_actionable());
    }

    #[test]
    fn an_unclassified_path_is_reported_and_makes_the_plan_unactionable() {
        let plan = plan(&planner(), &["somewhere/unknown/file.txt".to_string()]);
        assert!(!plan.is_actionable());
        assert!(plan.unclassified.contains("somewhere/unknown/file.txt"));
    }

    #[test]
    fn documentation_changes_are_not_a_failure() {
        let plan = plan(&planner(), &["docs/README.md".to_string()]);
        assert!(plan.is_actionable());
        assert!(plan.packages.is_empty());
    }

    #[test]
    fn a_crate_manifest_change_selects_that_crate() {
        let plan = plan(
            &planner(),
            &["crates/kernel/phoenix-core/Cargo.toml".to_string()],
        );
        assert!(plan.packages.contains("phoenix-core"));
    }

    #[test]
    fn a_windows_separator_change_selects_that_crate() {
        let plan = plan(
            &planner(),
            &["crates\\kernel\\phoenix-core\\src\\lib.rs".to_string()],
        );
        assert!(plan.packages.contains("phoenix-core"));
        assert!(plan.packages.contains("phoenix-tools"));
        assert!(plan.packages.contains("phoenix-agent"));
        assert!(plan.is_actionable());
    }

    #[test]
    fn a_windows_separator_manifest_change_selects_that_crate() {
        let plan = plan(
            &planner(),
            &["crates\\kernel\\phoenix-core\\Cargo.toml".to_string()],
        );
        assert!(plan.packages.contains("phoenix-core"));
        assert!(plan.is_actionable());
    }

    #[test]
    fn a_deeply_nested_crate_path_selects_that_package() {
        let mut nested = planner();
        nested
            .packages
            .insert("phoenix-storage-surrealdb".to_string());
        let deep = "crates/platform/storage/phoenix-storage-surrealdb/src/repositories/proactive_repository.rs";
        assert_eq!(
            package_for_path(&nested, deep).as_deref(),
            Some("phoenix-storage-surrealdb")
        );
        let win = "crates\\platform\\storage\\phoenix-storage-surrealdb\\src\\lib.rs";
        assert_eq!(
            package_for_path(&nested, win).as_deref(),
            Some("phoenix-storage-surrealdb")
        );
        assert_eq!(
            classify_path(&nested, &format!("\\{deep}")),
            Origin::Unclassified
        );
        assert_eq!(classify_path(&nested, deep), Origin::Package);
        let nested_plan = plan(&nested, &[deep.to_string()]);
        assert!(nested_plan.packages.contains("phoenix-storage-surrealdb"));
        assert!(nested_plan.is_actionable());
    }

    #[test]
    fn a_nested_crate_manifest_change_selects_that_crate() {
        let mut nested = planner();
        nested
            .packages
            .insert("phoenix-storage-surrealdb".to_string());
        let manifest = "crates/platform/storage/phoenix-storage-surrealdb/Cargo.toml";
        assert_eq!(classify_path(&nested, manifest), Origin::Package);
        assert_eq!(
            package_for_path(&nested, manifest).as_deref(),
            Some("phoenix-storage-surrealdb")
        );
    }
}
