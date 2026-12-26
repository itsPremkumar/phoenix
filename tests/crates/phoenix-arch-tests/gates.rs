//! The engineering gates.
//!
//! Wired as the `gates-crates` integration target of the restored
//! `phoenix-arch-tests` workspace crate (see its Cargo.toml), so these
//! assertions run under `cargo test --workspace`.
//!
//! These run as part of `cargo test --workspace`, which is Phoenix's gate. They cannot
//! be skipped by forgetting to run a script, and they fail with the same output as
//! every other test.
//!
//! Each gate is *declarative*: the expected state lives in a file next to the crate, so
//! tightening a rule is a diff a reviewer can read.

use std::collections::{BTreeMap, BTreeSet};

use phoenix_arch_tests::{
    affected, boundaries, composition, declarations_dir, gates, panics, registration, repo_root,
    sources,
};

/// The dependency boundary matrix holds.
#[test]
fn the_dependency_boundaries_are_respected() {
    let matrix = boundaries::load_matrix(&declarations_dir().join("boundaries.toml"))
        .expect("the boundary matrix parses");
    let edges =
        boundaries::workspace_edges(&repo_root().join("crates"), &repo_root().join("Cargo.toml"))
            .expect("the workspace manifests are readable");
    let found = boundaries::violations(&matrix, &edges);
    assert!(
        found.is_empty(),
        "undeclared dependency edges:\n{}",
        found
            .iter()
            .map(|violation| format!("  {violation}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Every workspace crate is declared in the boundary matrix.
///
/// An undeclared crate has no declared edges, so nothing stops it from depending on
/// anything. That is how a boundary matrix quietly stops being a boundary.
#[test]
fn every_workspace_crate_is_declared() {
    let matrix = boundaries::load_matrix(&declarations_dir().join("boundaries.toml"))
        .expect("the boundary matrix parses");
    let edges =
        boundaries::workspace_edges(&repo_root().join("crates"), &repo_root().join("Cargo.toml"))
            .expect("the workspace manifests are readable");
    let undeclared = boundaries::undeclared_crates(&matrix, &edges);
    assert!(
        undeclared.is_empty(),
        "crates that are not declared in the boundary matrix: {undeclared:?}"
    );
}

/// The boundary matrix does not declare an edge that does not exist.
///
/// A stale declaration hides a real edge: the matrix says the edge is allowed, and
/// nothing complains when it disappears, so the coupling is never noticed.
#[test]
fn the_boundary_matrix_does_not_declare_edges_that_do_not_exist() {
    let matrix = boundaries::load_matrix(&declarations_dir().join("boundaries.toml"))
        .expect("the boundary matrix parses");
    let edges =
        boundaries::workspace_edges(&repo_root().join("crates"), &repo_root().join("Cargo.toml"))
            .expect("the workspace manifests are readable");
    assert!(
        !edges.is_empty(),
        "the workspace walk found no crates; an empty walk makes this gate vacuous"
    );
    let members = gates::workspace_members(&repo_root().join("Cargo.toml"))
        .expect("the workspace members are readable");
    for member in &members {
        assert!(
            edges.contains_key(&member.package),
            "the workspace member `{}` is missing from the dependency edges",
            member.package
        );
    }
    let mut stale: Vec<String> = Vec::new();
    for (crate_name, allowed) in &matrix.crates {
        let Some(actual) = edges.get(crate_name) else {
            stale.push(format!("{crate_name} (it is not a crate in the tree)"));
            continue;
        };
        for dependency in allowed {
            if !actual.contains(dependency) {
                stale.push(format!("{crate_name} -> {dependency}"));
            }
        }
    }
    assert!(
        stale.is_empty(),
        "the boundary matrix declares edges that do not exist:\n  {}\n\
         Remove them, or restore the dependency. A stale declaration hides a real edge.",
        stale.join("\n  ")
    );
}

/// No crate is over its composition budget.
#[test]
fn no_crate_is_over_its_composition_budget() {
    let budget: composition::CompositionBudget = toml::from_str(
        &std::fs::read_to_string(declarations_dir().join("composition_budget.toml"))
            .expect("the composition budget is readable"),
    )
    .expect("the composition budget parses");
    let measured = composition::measure_crates(&repo_root().join("crates"));
    let over: Vec<String> = composition::findings(&budget, &measured)
        .into_iter()
        .filter(composition::BudgetFinding::is_over)
        .map(|finding| {
            format!(
                "{} is {} lines, over its budget of {} (+{})",
                finding.crate_name,
                finding.lines,
                finding.budget,
                finding.lines - finding.budget
            )
        })
        .collect();
    assert!(
        over.is_empty(),
        "crates over their composition budget:\n  {}\n\
         Split the crate, or raise its budget deliberately in \
         `crates/kernel/phoenix-arch-tests/composition_budget.toml`.",
        over.join("\n  ")
    );
}

/// No file gained a panic.
#[test]
fn no_file_gained_a_panic() {
    let baseline: panics::PanicBaseline = toml::from_str(
        &std::fs::read_to_string(declarations_dir().join("no_panics_baseline.toml"))
            .expect("the panic baseline is readable"),
    )
    .expect("the panic baseline parses");
    let measured = panics::measure_crates(&repo_root().join("crates"));
    let worse: Vec<String> = panics::findings(&baseline, &measured)
        .into_iter()
        .filter(panics::PanicFinding::is_worse)
        .map(|finding| {
            format!(
                "{}: {} panics, the baseline allows {}",
                finding.file, finding.current, finding.baseline
            )
        })
        .collect();
    assert!(
        worse.is_empty(),
        "files that gained a panic:\n  {}\n\
         Handle the error instead of unwrapping it, or prove the panic is impossible \
         with a test.",
        worse.join("\n  ")
    );
}

/// Every test file is compiled by a Cargo target, or is a reviewed orphan.
///
/// Cargo discovers nothing from the repository-level `tests/` tree: an
/// unregistered file never compiles and rots silently. The baseline records
/// the reviewed legacy remainder and may only shrink.
#[test]
fn every_test_file_is_registered() {
    let baseline: registration::OrphanBaseline = toml::from_str(
        &std::fs::read_to_string(declarations_dir().join("orphan_test_baseline.toml"))
            .expect("the orphan test baseline is readable"),
    )
    .expect("the orphan test baseline parses");
    let found = registration::unregistered_test_files(&repo_root())
        .expect("the test tree and the workspace manifests are readable");
    let mut problems = registration::new_orphan_findings(&found, &baseline);
    problems.extend(registration::stale_orphan_findings(&found, &baseline));
    assert!(
        problems.is_empty(),
        "test files outside a Cargo target:\n  {}\n\
         Register the file in its crate's Cargo.toml or delete it; the baseline only shrinks.",
        problems.join("\n  ")
    );
}

/// The affected-area planner classifies the workspace it is run against.
///
/// A planner that cannot classify the workspace's own layout is not a planner.
#[test]
fn the_affected_area_planner_classifies_the_workspace() {
    let planner = workspace_planner().expect("the workspace planner");
    let plan = affected::plan(
        &planner,
        &["crates/kernel/phoenix-core/src/lib.rs".to_string()],
    );
    assert!(plan.is_actionable());
    assert!(plan.packages.contains("phoenix-core"));
}

/// A change to the workspace manifest widens the plan to everything.
#[test]
fn a_workspace_manifest_change_widens_the_plan() {
    let planner = workspace_planner().expect("the workspace planner");
    let plan = affected::plan(&planner, &["Cargo.toml".to_string()]);
    assert!(plan.exhaustive);
    assert_eq!(plan.packages, planner.packages);
}

/// The planner refuses to ignore a path it does not understand.
#[test]
fn an_unclassified_path_makes_the_plan_unactionable() {
    let planner = workspace_planner().expect("the workspace planner");
    let plan = affected::plan(&planner, &["mystery/thing.txt".to_string()]);
    assert!(!plan.is_actionable());
}

/// The source-level invariants hold.
///
/// Some properties cannot be expressed in the type system — a type that must *not*
/// implement `Deserialize`, for instance — and those are enforced by reading the
/// source.
#[test]
fn the_source_level_invariants_hold() {
    for rule in sources::rules() {
        let path = repo_root().join(&rule.file);
        let contents = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()));
        let problems = sources::check_file(&path, &contents);
        assert!(
            problems.is_empty(),
            "source invariant broken in {}:\n  {}\n  {}\n",
            rule.file,
            problems.join("\n  "),
            rule.because
        );
    }
}

/// The planner built for this workspace.
fn workspace_planner() -> Option<affected::Planner> {
    let mut planner = affected::Planner::default();
    let edges =
        boundaries::workspace_edges(&repo_root().join("crates"), &repo_root().join("Cargo.toml"))
            .ok()?;
    planner.packages = edges.keys().cloned().collect();

    // A change to a crate must be tested with the crates that depend on it, or a
    // breaking change in a shared crate is caught only by whoever happened to touch
    // the dependent.
    let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (crate_name, dependencies) in &edges {
        for dependency in dependencies {
            dependents
                .entry(dependency.clone())
                .or_default()
                .insert(crate_name.clone());
        }
    }
    planner.dependents = dependents;
    Some(planner)
}
