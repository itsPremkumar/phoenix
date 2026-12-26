// Wired as the `gates-integration` integration target of the restored
// `phoenix-arch-tests` workspace crate (see its Cargo.toml), so these gates
// run under `cargo test --workspace`. Baselines live in that crate's
// `baselines/` directory.
use std::collections::BTreeMap;

use phoenix_arch_tests::gates::{
    self, CompatCountBaseline, ConcernBaseline, EngineDepBaseline, SurrealFilesBaseline,
    SurrealVersionsBaseline, UnreachableCrateBaseline, UnusedDepsBaseline,
};
use phoenix_arch_tests::{declarations_dir, repo_root};

fn members() -> Result<Vec<gates::Member>, gates::GateError> {
    gates::workspace_members(&repo_root().join("Cargo.toml"))
}

fn workspace() -> Result<BTreeMap<String, gates::WorkspaceDependency>, gates::GateError> {
    gates::workspace_dependencies(&repo_root().join("Cargo.toml"))
}

#[test]
fn g2_engine_deps_match_the_baseline() -> Result<(), gates::GateError> {
    let baseline: EngineDepBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g2-engine-deps.json"))
            .expect("the G2 baseline is committed"),
    )
    .expect("the G2 baseline parses");
    let current = gates::engine_dep_crates(&members()?, &workspace()?);
    let findings = gates::engine_dep_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new engine dependencies outside the storage provider and the hosts: {findings:?}"
    );
    Ok(())
}

#[test]
fn g3_surreal_files_match_the_baseline() -> Result<(), gates::GateError> {
    let baseline: SurrealFilesBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g3-surrealql-files.json"))
            .expect("the G3 baseline is committed"),
    )
    .expect("the G3 baseline parses");
    let current = gates::surreal_files(&repo_root(), &members()?);
    let findings = gates::surreal_file_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new files touch Surreal outside the storage provider: {findings:?}"
    );
    Ok(())
}

#[test]
fn g4_no_new_unused_workspace_deps() -> Result<(), gates::GateError> {
    let baseline: UnusedDepsBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g4-unused-workspace-deps.json"))
            .expect("the G4 baseline is committed"),
    )
    .expect("the G4 baseline parses");
    let current = gates::unused_workspace_deps(&repo_root(), &members()?);
    let findings = gates::unused_dep_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new declared-but-unused workspace dependencies: {findings:?}"
    );
    Ok(())
}

#[test]
fn g5_no_new_surrealdb_version_skew() -> Result<(), gates::GateError> {
    let baseline: SurrealVersionsBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g5-surrealdb-versions.json"))
            .expect("the G5 baseline is committed"),
    )
    .expect("the G5 baseline parses");
    let current = gates::surrealdb_requirements(&members()?, &workspace()?);
    let findings = gates::surreal_version_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new surrealdb version requirements diverge from the workspace pin: {findings:?}"
    );
    Ok(())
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
fn g7_no_concern_gains_a_second_owner() -> Result<(), gates::GateError> {
    let baseline: ConcernBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g7-concern-owners.json"))
            .expect("the G7 baseline is committed"),
    )
    .expect("the G7 baseline parses");
    let current = gates::concern_owners(&repo_root(), &members()?);
    let findings = gates::concern_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "a concern gained a second owner, or lost the one it had: {findings:?}"
    );
    Ok(())
}

#[test]
fn g8_no_new_unreachable_crates() -> Result<(), gates::GateError> {
    let baseline: UnreachableCrateBaseline = serde_json::from_str(
        &std::fs::read_to_string(gates::baselines_dir().join("g8-unreachable-crates.json"))
            .expect("the G8 baseline is committed"),
    )
    .expect("the G8 baseline parses");
    let current = gates::unreachable_crates(&members()?);
    let findings = gates::unreachable_crate_findings(&baseline, &current);
    assert!(
        findings.is_empty(),
        "new crates nothing depends on: {findings:?}"
    );
    Ok(())
}

#[test]
fn g8_every_unwired_crate_is_declared_with_a_reason() -> Result<(), gates::GateError> {
    let manifest = repo_root()
        .join("crates")
        .join("kernel")
        .join("phoenix-arch-tests")
        .join(gates::UNWIRED_MANIFEST);
    let declared = gates::declared_unwired(&manifest).expect("the unwired manifest parses");
    let current = gates::unreachable_crates(&members()?);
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
    Ok(())
}

#[test]
fn g9_every_compat_shim_resolves() -> Result<(), gates::GateError> {
    let findings = gates::unresolved_shim_findings(&repo_root(), &members()?);
    assert!(
        findings.is_empty(),
        "a compat shim points at a module that is not there: {findings:?}"
    );
    Ok(())
}

#[test]
fn g10_every_crate_says_what_it_is() {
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
    let findings = gates::bot_vocabulary_findings(&repo_root());
    assert!(
        findings.is_empty(),
        "a bot name is declared by a crate that does not own it: {findings:?}"
    );
}

#[test]
fn g12_every_shared_name_has_a_decision() -> Result<(), Box<dyn std::error::Error>> {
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

    // The old gate built its "expected" baseline from the *current* findings
    // and then asserted that the recorded baseline contained them. Any
    // decision could be silently revoked by deleting its baseline entry, and
    // the freshly-built baseline was thrown away (`let _ = baseline;`).
    // Compare the two sets exactly in both directions instead.
    let recorded = load_vocabulary_baseline()?;
    // BTreeSet iteration is already sorted; collect into a Vec for an exact
    // two-way comparison against the sorted findings.
    let expected: Vec<String> = recorded.names.iter().cloned().collect();
    let mut actual: Vec<String> = findings
        .iter()
        .map(|finding| finding.name.clone())
        .collect();
    actual.sort();
    assert_eq!(
        expected, actual,
        "the shared-vocabulary baseline is stale: a name was added, or a decision was \
         revoked by removing its entry. Update g12-shared-vocabulary.json deliberately."
    );
    Ok(())
}

#[test]
fn g14_external_crate_boundaries_hold() -> Result<(), gates::GateError> {
    let matrix = phoenix_arch_tests::external_boundaries::load_matrix(
        &declarations_dir().join("external_boundaries.toml"),
    )
    .expect("the external boundary matrix parses");
    // Cargo also treats path dependencies as workspace members, so the
    // explicit `[workspace] members` list misses crates that really build.
    // Discover every crate in the tree instead of trusting the list.
    let members = gates::tree_crates(&repo_root());
    let workspace = workspace()?;
    let declarations = phoenix_arch_tests::external_boundaries::declaration_findings(
        &matrix, &members, &workspace,
    );
    assert!(
        declarations.is_empty(),
        "the external boundary matrix is not enforceable:\n  {}",
        declarations.join("\n  ")
    );
    let found = phoenix_arch_tests::external_boundaries::findings(&matrix, &members, &workspace);
    assert!(
        found.is_empty(),
        "external crates used outside their allowed workspace crates:\n{}",
        found
            .iter()
            .map(|violation| format!("  {violation}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    Ok(())
}

fn load_vocabulary_baseline() -> Result<gates::VocabularyBaseline, Box<dyn std::error::Error>> {
    let path = repo_root()
        .join("crates")
        .join("kernel")
        .join("phoenix-arch-tests")
        .join("baselines")
        .join("g12-shared-vocabulary.json");
    let contents = std::fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&contents)?)
}
