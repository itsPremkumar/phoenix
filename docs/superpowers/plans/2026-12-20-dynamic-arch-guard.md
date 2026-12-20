# Architecture Guard Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Phoenix's architecture gates actually guard the dynamic-coding boundaries: repair the vacuous boundary scan and add an external-crate boundary check that pins `boa_engine` to `phoenix-code-mode`.

**Architecture:** `phoenix-arch-tests/src/boundaries.rs` currently reads only the immediate children of `crates/`, so on the nested layout it produces an empty edge map and every boundary test passes vacuously. Task 1 replaces the flat `read_dir` with a recursive manifest walk and re-establishes the ratchet. Task 2 adds a declarative `external_boundaries.toml` (external crate -> allowed workspace crates) enforced by a new `external_boundaries` module in the `gates-integration` suite.

**Tech Stack:** Rust 2021 (MSRV 1.87), `walkdir`, `toml`, `serde`, `thiserror`, `tempfile` (dev), the existing `phoenix-arch-tests` gate harness.

**Spec:** No standalone spec. Grounded in the Workstream E findings at `.superpowers/sdd/dynamic-coding-runtime/workstream-e-findings.md` and the repository survey of 2026-12-20.

## Global Constraints

- Phoenix uses one external SurrealDB server; never add embedded storage features (`kv-mem`, `kv-surrealkv`, `embedded-db`).
- No `#[allow]`/`#![allow]`/`#[expect]`/lint overrides, no `unsafe`, no `unwrap`/`expect`/`panic!` in production code. Tests follow the crate's existing conventions.
- Never weaken or delete tests. A gate that passes vacuously is a defect, not coverage.
- Keep one source of truth: expected state lives in declaration files next to the crate (`boundaries.toml`, `external_boundaries.toml`), never inline in a test.
- Cargo gates: `$env:CARGO_TARGET_DIR='C:\phx-t'` and `-j 1`.
- New Cargo gates (AGENTS.md, changed 2026-12-20): `$env:CARGO_BUILD_WARNINGS='deny'` for `cargo check --workspace --all-targets --locked`; Clippy `-D warnings`; the PowerShell rustdoc gate with `--locked`; `cargo check -p phoenix-cli --no-default-features --locked`.
- The host's workspace gates are red on pre-existing `phoenix-storage-*` compile errors at HEAD; report them, never hide them. `rustdoc.exe` is missing on this host: record the doc gate as unverified.
- Stage and commit only this task's files.

## Review Focus

1. The boundary scan reading nested crates but silently skipping a zone (hidden dir, `target`, or a parse error swallowed) - Task 1.
2. A crate whose external dependency is declared with `package = ...` or `workspace = true` escaping the external boundary - Task 2.
3. The external gate passing vacuously because the member list is empty - Tasks 1 and 2.
4. The boundary ratchet being "fixed" by deleting entries instead of adding the real edges - Task 1.

---

### Task 1: Recursive workspace edge discovery

**Files:**
- Modify: `crates/kernel/phoenix-arch-tests/src/boundaries.rs` (`workspace_edges`, lines 62-149)
- Modify: `crates/kernel/phoenix-arch-tests/boundaries.toml` (only if the repaired gate reports missing or stale declarations)
- Test: `#[cfg(test)] mod tests` in `boundaries.rs`

**Interfaces:**
- Consumes: nothing.
- Produces: `fn manifests_under(crates_dir: &Path) -> Result<Vec<std::path::PathBuf>, BoundaryError>` (private), returning every crate `Cargo.toml` under `crates_dir`, recursively, in deterministic sorted order, skipping any entry whose path component is `target`, `.git`, or starts with `.`.
- `workspace_edges(crates_dir, workspace_manifest)` keeps its exact signature and behavior, but reads `manifests_under(crates_dir)` instead of `std::fs::read_dir`.

- [ ] **Step 1: Write the failing test**

In a new `#[cfg(test)] mod tests` at the end of `boundaries.rs`:

```rust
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
    assert_eq!(edges.keys().cloned().collect::<Vec<_>>(), vec!["real".to_string()]);
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-arch-tests nested_crate_manifests_are_read -j 1`
Expected: FAIL - `edges` is empty because `crates/` has no direct `Cargo.toml` children in the fixture.

- [ ] **Step 3: Implement**

Add `manifests_under` using `walkdir::WalkDir::new(crates_dir).into_iter().filter_entry(|entry| !is_skipped(entry.path()))` where `is_skipped` compares only the entry's file name against `target`/`.git` and the leading-dot rule. Collect entries whose file name is `Cargo.toml`, sort the paths, and return them. In `workspace_edges`, replace the `read_dir` loop with a loop over `manifests_under(crates_dir)?`; keep the manifest parsing and edge construction exactly as they are.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-arch-tests --test gates-crates -j 1`
Expected: PASS - including `the_dependency_boundaries_are_respected`, `every_workspace_crate_is_declared` and `the_boundary_matrix_does_not_declare_edges_that_do_not_exist`, which now check real edges. If they report missing or stale declarations, update `boundaries.toml` to the actual graph (add real edges, remove stale ones) - never delete a crate's entry to silence it.

- [ ] **Step 5: Commit (only if this run is authorized to commit)**

```bash
git add crates/kernel/phoenix-arch-tests/src/boundaries.rs crates/kernel/phoenix-arch-tests/boundaries.toml
git commit -m "fix(arch-tests): discover nested workspace manifests"
```

---

### Task 2: External-crate boundary gate

**Files:**
- Create: `crates/kernel/phoenix-arch-tests/external_boundaries.toml`
- Create: `crates/kernel/phoenix-arch-tests/src/external_boundaries.rs`
- Modify: `crates/kernel/phoenix-arch-tests/src/lib.rs` (register and re-export the module)
- Modify: `tests/integration/phoenix-arch-tests/gates.rs` (one new test)

**Interfaces:**
- Consumes: `gates::{workspace_members, MemberManifest}` (`crates/kernel/phoenix-arch-tests/src/gates.rs:47,170`), `DependencySpec` accessors.
- Produces:
  - `pub struct ExternalBoundary { pub allowed_in: BTreeSet<String> }` and `pub struct ExternalMatrix { pub crates: BTreeMap<String, ExternalBoundary> }`
  - `pub fn load_matrix(path: &Path) -> Result<ExternalMatrix, BoundaryError>` (reuse `boundaries::BoundaryError`)
  - `pub fn findings(matrix: &ExternalMatrix, members: &[Member]) -> Vec<ExternalViolation>` where `pub struct ExternalViolation { pub external: String, pub crate_name: String }` implementing `Display` as `{crate_name} may not depend on {external}`.
- Config format:

```toml
[crates.boa_engine]
allowed_in = ["phoenix-code-mode"]
```

- [ ] **Step 1: Write the failing tests**

In `external_boundaries.rs`:

```rust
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
```

where `member(name, dependencies)` builds a `gates::Member` for the test (construct it from the real types - read `gates.rs` for the exact `Member`/`MemberManifest` shape and keep the helper private to the test module).

In `tests/integration/phoenix-arch-tests/gates.rs`, next to the other G-gates:

```rust
#[test]
fn g14_external_crate_boundaries_hold() {
    let matrix = phoenix_arch_tests::external_boundaries::load_matrix(
        &declarations_dir().join("external_boundaries.toml"),
    )
    .expect("the external boundary matrix parses");
    let members = phoenix_arch_tests::gates::workspace_members(&repo_root().join("Cargo.toml"))
        .expect("the workspace members are readable");
    let found = phoenix_arch_tests::external_boundaries::findings(&matrix, &members);
    assert!(
        found.is_empty(),
        "external crates used outside their allowed workspace crates:\n{}",
        found
            .iter()
            .map(|violation| format!("  {violation}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-arch-tests -j 1`
Expected: FAIL to compile - the `external_boundaries` module does not exist.

- [ ] **Step 3: Implement**

Mirror `boundaries.rs`'s structure: serde types for the TOML, `load_matrix` reading a file, `parse_matrix(contents, label)` for tests, and `findings` iterating members' external dependencies. A dependency is external when it is not a workspace path dependency; reuse the `MemberManifest::all_dependencies()` output and treat any dependency whose `package_name` matches a matrix key as governed (handle the `package = ...` rename case). Do not special-case `boa_engine` in Rust code - the matrix is the single source of truth.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-arch-tests -j 1`
Expected: PASS. Confirm the gate actually bites: temporarily add `boa_engine.workspace = true` to another crate's manifest, re-run, see the finding, then revert.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/kernel/phoenix-arch-tests/external_boundaries.toml crates/kernel/phoenix-arch-tests/src/external_boundaries.rs crates/kernel/phoenix-arch-tests/src/lib.rs tests/integration/phoenix-arch-tests/gates.rs
git commit -m "feat(arch-tests): guard external crate boundaries"
```

---

## Final Verification

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
cargo test -p phoenix-arch-tests -j 1
$env:CARGO_BUILD_WARNINGS='deny'
cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS='-D warnings'
cargo doc --workspace --no-deps --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
```

The workspace gates are currently red on pre-existing `phoenix-storage-*` compile errors; record the exact exit codes and never report them as green. The doc gate is unverified while `rustdoc.exe` is missing.
