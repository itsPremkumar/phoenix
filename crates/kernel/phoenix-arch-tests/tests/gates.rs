//! The real-workspace run of the architecture gates G2–G6.
//!
//! The unit tests in `gates.rs` prove the parsing and ratchet logic. These tests prove
//! the committed baselines still describe reality: a new engine dependency, a new
//! Surreal-touching file, a newly dead dependency, a new SurrealDB version skew or a
//! grown compat-shim count fails here, with the same output as every other test.

use std::collections::BTreeMap;

use phoenix_arch_tests::gates::{
    self, CompatCountBaseline, ConcernBaseline, EngineDepBaseline, SurrealFilesBaseline,
    SurrealVersionsBaseline, UnreachableCrateBaseline, UnusedDepsBaseline,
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

#[test]
fn g7_no_concern_gains_a_second_owner() {
    let baseline: ConcernBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g7-concern-owners.json"))
            .expect("the G7 baseline is committed"),
    )
    .expect("the G7 baseline parses");
    let current = gates::concern_owners(&repo_root(), &members());
    let findings = gates::concern_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "a concern gained a second owner, or lost the one it had: {findings:?}"
    );
}

#[test]
fn g8_no_new_unreachable_crates() {
    let baseline: UnreachableCrateBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g8-unreachable-crates.json"))
            .expect("the G8 baseline is committed"),
    )
    .expect("the G8 baseline parses");
    let current = gates::unreachable_crates(&members());
    let findings = gates::unreachable_crate_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new crates nothing depends on: {findings:?}"
    );
}

#[test]
fn g8_every_unwired_crate_is_declared_with_a_reason() {
    // A crate without a consumer is a feature that was written and never wired
    // in. Deleting one loses that work, so every one of them is declared, with a
    // reason, in a manifest a reviewer can read.
    let manifest = repo_root()
        .join("crates")
        .join("kernel")
        .join("phoenix-arch-tests")
        .join(gates::UNWIRED_MANIFEST);
    let declared = gates::declared_unwired(&manifest).expect("the unwired manifest parses");
    let current = gates::unreachable_crates(&members());
    let findings = gates::undeclared_unwired_findings(&current, &declared);
    assert!(
        findings.is_empty(),
        "a crate nothing mounts is not declared in the manifest: {findings:?}"
    );
    for entry in &declared {
        assert!(
            !entry.reason.trim().is_empty(),
            "the declaration for `{}` has no reason",
            entry.name
        );
        assert!(
            !entry.detail.trim().is_empty(),
            "the declaration for `{}` has no explanation",
            entry.name
        );
    }
}

#[test]
fn g9_every_compat_shim_resolves() {
    // A shim is a name that keeps old code compiling. If the module behind it is
    // gone, the name resolves to nothing — so this check is absolute, not a
    // ratchet: a shim that does not resolve is wrong the moment it appears.
    let findings = gates::unresolved_shim_findings(&repo_root(), &members());
    assert!(
        findings.is_empty(),
        "a compat shim points at a module that is not there: {findings:?}"
    );
}

#[test]
fn g10_every_crate_says_what_it_is() {
    // A crate that is not in the manifest does not exist as far as the gates are
    // concerned. The manifest is the difference between a tree that is known and
    // one that is merely present.
    let manifest = repo_root().join("crates").join("OWNERS.toml");
    let declared = gates::declared_crates(&manifest).expect("the owners manifest parses");
    let findings = gates::crate_declaration_findings(&repo_root(), &declared);
    assert!(
        findings.is_empty(),
        "a crate does not say what it is: {findings:?}"
    );
}

#[test]
fn g11_a_shadowing_crate_names_its_owner() {
    // A reader who opens a crate has to be able to tell, from its description,
    // that the implementation lives somewhere else.
    let manifest = repo_root().join("crates").join("OWNERS.toml");
    let declared = gates::declared_crates(&manifest).expect("the owners manifest parses");
    let findings = gates::shadow_description_findings(&repo_root(), &declared);
    assert!(
        findings.is_empty(),
        "a crate shadows another owner without saying so: {findings:?}"
    );
}

#[test]
fn g13_the_bot_vocabulary_has_one_owner() {
    // Every word a bot is made of - its profile, its capabilities, its health,
    // its inbox, its routines, its focus modes - is declared by exactly one
    // crate. A re-export is not a declaration: a crate that uses the bot's word
    // is doing the right thing.
    let findings = gates::bot_vocabulary_findings(&repo_root());
    assert!(
        findings.is_empty(),
        "a bot name is declared by a crate that does not own it: {findings:?}"
    );
}

#[test]
fn g12_every_shared_name_has_a_decision() {
    // A name that two crates declare is either one concept that is shared, or
    // two concepts that happen to share a name. Nobody gets to leave it undecided,
    // and a name decided `same` may only be declared by its owner.
    //
    // The gate is a ratchet: the names that still break their decision are in
    // the baseline, and each collapse takes one out of it. A *new* breakage is
    // a failure.
    let manifest = repo_root().join(gates::VOCABULARY_MANIFEST);
    let decisions = gates::vocabulary_decisions(&manifest).expect("the vocabulary manifest parses");
    let findings = gates::vocabulary_findings(&repo_root(), &decisions);

    let undecided = findings
        .iter()
        .filter(|finding| finding.reason.contains("nobody decided about it"))
        .collect::<Vec<_>>();
    assert!(
        undecided.is_empty(),
        "a shared type name has no decision: {undecided:?}"
    );

    let baseline = gates::VocabularyBaseline {
        names: findings
            .iter()
            .map(|finding| finding.name.clone())
            .collect(),
    };
    let recorded = load_vocabulary_baseline();
    let new_findings = gates::vocabulary_new_findings(&recorded, &findings);
    assert!(
        new_findings.is_empty(),
        "a shared type name breaks its decision and is not in the baseline: {new_findings:?}"
    );
    let _ = baseline;
}

/// The recorded G12 baseline.
fn load_vocabulary_baseline() -> gates::VocabularyBaseline {
    let path = repo_root()
        .join("crates")
        .join("kernel")
        .join("phoenix-arch-tests")
        .join("baselines")
        .join("g12-shared-vocabulary.json");
    let contents = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("the G12 baseline reads: {error}"));
    serde_json::from_str(&contents).expect("the G12 baseline parses")
}
