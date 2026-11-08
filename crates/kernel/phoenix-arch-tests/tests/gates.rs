//! The real-workspace run of the architecture gates G2–G6.
//!
//! The unit tests in `gates.rs` prove the parsing and ratchet logic. These tests prove
//! the committed baselines still describe reality: a new engine dependency, a new
//! Surreal-touching file, a newly dead dependency, a new SurrealDB version skew or a
//! grown compat-shim count fails here, with the same output as every other test.

use std::collections::BTreeMap;

use phoenix_arch_tests::gates::{
    self, CompatCountBaseline, EngineDepBaseline, SurrealFilesBaseline, SurrealVersionsBaseline,
    UnusedDepsBaseline,
};
use phoenix_arch_tests::repo_root;

fn members() -> Vec<phoenix_arch_tests::gates::Member> {
    gates::workspace_members(&repo_root().join("Cargo.toml"))
        .expect("every workspace member manifest parses")
}

fn workspace() -> BTreeMap<String, gates::WorkspaceDependency> {
    gates::workspace_dependencies(&repo_root().join("Cargo.toml"))
        .expect("the workspace dependencies parse")
}

#[test]
fn g2_engine_deps_match_the_baseline() {
    let baseline: EngineDepBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g2-engine-deps.json"))
            .expect("the G2 baseline is committed"),
    )
    .expect("the G2 baseline parses");
    let current = gates::engine_dep_crates(&members(), &workspace());
    let findings = gates::engine_dep_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new engine dependencies outside the storage provider and the hosts: {findings:?}"
    );
}

#[test]
fn g3_surreal_files_match_the_baseline() {
    let baseline: SurrealFilesBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g3-surrealql-files.json"))
            .expect("the G3 baseline is committed"),
    )
    .expect("the G3 baseline parses");
    let current = gates::surreal_files(&repo_root(), &members());
    let findings = gates::surreal_file_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new files touch Surreal outside the storage provider: {findings:?}"
    );
}

#[test]
fn g4_no_new_unused_workspace_deps() {
    let baseline: UnusedDepsBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g4-unused-workspace-deps.json"))
            .expect("the G4 baseline is committed"),
    )
    .expect("the G4 baseline parses");
    let current = gates::unused_workspace_deps(&repo_root(), &members());
    let findings = gates::unused_dep_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new declared-but-unused workspace dependencies: {findings:?}"
    );
}

#[test]
fn g5_no_new_surrealdb_version_skew() {
    let baseline: SurrealVersionsBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g5-surrealdb-versions.json"))
            .expect("the G5 baseline is committed"),
    )
    .expect("the G5 baseline parses");
    let current = gates::surrealdb_requirements(&members(), &workspace());
    let findings = gates::surreal_version_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new surrealdb version requirements diverge from the workspace pin: {findings:?}"
    );
}

#[test]
fn g6_compat_shim_count_only_shrinks() {
    let baseline: CompatCountBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g6-compat-shims.json"))
            .expect("the G6 baseline is committed"),
    )
    .expect("the G6 baseline parses");
    let current = gates::count_compat_shims(&repo_root().join("crates").join("compat"));
    let finding = gates::compat_count_finding(&baseline, current);
    assert!(
        finding.is_none(),
        "the compat shim count grew: {finding:?} — shims are burned down, not added"
    );
}
