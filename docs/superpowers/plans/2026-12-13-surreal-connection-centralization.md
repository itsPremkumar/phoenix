# SurrealDB Connection Centralization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make `phoenix-surreal-engine` the single owner of SurrealDB connection identity (endpoint, namespace, database, credentials, environment resolution), and make every other crate consume it instead of redefining its own endpoint enum, config struct or namespace constants.

**Architecture:** `phoenix-surreal-engine` already owns `SurrealEndpoint` (Local/Remote), `SurrealConfig`, `DatabaseSettings`, environment resolution (`PHOENIX_SURREAL_ENDPOINT`, `PHOENIX_ENDPOINTS_FILE`, `config/endpoints.json`) and the isolated-test policy (`PHOENIX_TEST_SURREAL_ENDPOINT`, namespace `phoenix_test`). The storage facade re-exports it (`phoenix_storage_surrealdb::config::SurrealEndpoint`), so hosts already use the canonical type. The remaining copies live in `phoenix-durable-storage`, `phoenix-memory-letta`, `phoenix-subagents`, `phoenix-swarm` and one `cfg(test)` literal in `phoenix-superagent`. This plan publishes the canonical constants, replaces the copies, rejects the unsupported `Local` client endpoint at every consumer, and adds an architecture gate that prevents `surrealdb::engine::any::connect` from reappearing outside the engine crate.

**Tech Stack:** Rust 1.99.1 workspace, `surrealdb = "=4.1.0"` (external server, `protocol-ws`/`protocol-http`/`rustls`), Tokio, PowerShell QA scripts, Node documentation checks.

**Spec:** [`docs/architecture/SURREALDB_ARCHITECTURE.md`](../../architecture/SURREALDB_ARCHITECTURE.md) (connection lifecycle, tenancy, testing) and [`docs/PROJECT_FACTS.json`](../../PROJECT_FACTS.json) (verified counts).

## Global Constraints

- SurrealDB is the only durable store and is **always external**: never add `kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://` or a local client datastore.
- No new `#[allow]`/`#[expect]`, no `unwrap()`/`expect()`/`panic!` in production paths.
- Every touched crate keeps `[lints] workspace = true`.
- Credentials stay env/file references; never print a secret value (the existing `Debug` impl redacts the password).
- Tests that need a database use the isolated store from `powershell/tests/Run-IsolatedDbTests.ps1`, never the live store.
- Use `CARGO_TARGET_DIR=C:\phx-t` and `-j 1` for every cargo command on this host.
- Do not change public HTTP behavior or file formats.
- Preserve the existing error strings unless a task explicitly changes them.

## Review Focus

- A non-loopback endpoint without `wss://` or credentials must be rejected by every consumer, not only the engine.
- A `Local` endpoint reaching the client must fail with an actionable error instead of opening a local datastore.
- The `Debug` output of any connection config must never reveal a password.
- Test connections must use the `phoenix_test` namespace with a unique database name, never the production namespace.
- Owner-scoped repositories must keep binding the configured owner after the connection refactor.

---

## File Structure

- `crates/platform/storage/phoenix-surreal-engine/src/config.rs` — canonical constants and settings (owner).
- `crates/platform/storage/phoenix-storage-surrealdb/` and `phoenix-storage-facade/` — re-export surface (verify only).
- `crates/platform/durable/phoenix-durable-storage/src/backend.rs` and `phoenix-durable-plugin/src/plugin.rs` — remove the private endpoint enum.
- `crates/plugins/memory/phoenix-memory-letta/src/letta/{config,engine}.rs` — remove the private config types.
- `crates/plugins/delegation/phoenix-subagents/src/surreal_store.rs` — remove namespace constants.
- `crates/plugins/delegation/phoenix-swarm/src/{storage,s warms/store}/surrealdb.rs` — reconcile the two database names.
- `crates/plugins/proactive/phoenix-superagent/src/realtime.rs` — test namespace literal.
- `crates/kernel/phoenix-arch-tests/` — new connection-owner gate.
- `config/endpoints.json`, `config/schema/endpoints.schema.json`, `powershell/tests/Run-IsolatedDbTests.ps1` — test-store port centralization.
- `phoenix.toml.example`, `docs/architecture/SURREALDB_ARCHITECTURE.md` — operator documentation.

---

### Task 1: Publish canonical connection constants and helpers

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/config.rs:367-383`
- Test: inline `#[cfg(test)]` module in the same file

**Interfaces:**
- Produces: `pub const DEFAULT_NAMESPACE: &str = "phoenix";`
- Produces: `pub const DEFAULT_DATABASE: &str = "phoenix";`
- Produces: `pub const TEST_SURREAL_NAMESPACE: &str = "phoenix_test";`
- Produces: `pub fn default_surreal_config() -> SurrealConfig` (endpoint resolved from the environment, namespace/database defaults applied).

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn canonical_connection_defaults_are_published() {
    assert_eq!(DEFAULT_NAMESPACE, "phoenix");
    assert_eq!(DEFAULT_DATABASE, "phoenix");
    assert_eq!(TEST_SURREAL_NAMESPACE, "phoenix_test");
    let settings = DatabaseSettings { endpoint: Some("ws://127.0.0.1:8000".into()), ..Default::default() };
    let config = SurrealConfig::from_settings(&settings).expect("valid settings");
    assert_eq!(config.namespace, DEFAULT_NAMESPACE);
    assert_eq!(config.database, DEFAULT_DATABASE);
}
```

- [ ] **Step 2: Run it and see it fail**

Run: `cargo test -p phoenix-surreal-engine --lib canonical_connection_defaults_are_published -j 1`
Expected: FAIL (`DEFAULT_NAMESPACE` not found).

- [ ] **Step 3: Implement the constants and use them in `default_namespace` / `default_database` / `TEST_SURREAL_NAMESPACE`**

```rust
pub const DEFAULT_NAMESPACE: &str = "phoenix";
pub const DEFAULT_DATABASE: &str = "phoenix";
pub const TEST_SURREAL_NAMESPACE: &str = "phoenix_test";

fn default_namespace() -> String { DEFAULT_NAMESPACE.to_string() }
fn default_database() -> String { DEFAULT_DATABASE.to_string() }
```

- [ ] **Step 4: Run the test and the crate suite**

Run: `cargo test -p phoenix-surreal-engine --lib -j 1`
Expected: PASS (DB-backed tests require the isolated store; run them through `powershell/tests/Run-IsolatedDbTests.ps1`).

- [ ] **Step 5: Commit**

```bash
git add crates/platform/storage/phoenix-surreal-engine/src/config.rs
git commit -m "feat(storage): publish canonical SurrealDB connection constants"
```

---

### Task 2: Verify the canonical type is re-exported by the storage facade

**Files:**
- Inspect: `crates/platform/storage/phoenix-storage-surrealdb/src/lib.rs`, `phoenix-storage-facade/src/lib.rs`
- Test: `crates/platform/storage/phoenix-storage-surrealdb/tests/` (existing target)

**Interfaces:**
- Consumes: Task 1 constants.
- Produces: `phoenix_storage_surrealdb::{DEFAULT_NAMESPACE, DEFAULT_DATABASE, TEST_SURREAL_NAMESPACE, SurrealEndpoint, SurrealConfig}` re-exports.

- [ ] **Step 1: Write a compile-time test that imports each item from `phoenix_storage_surrealdb`**

```rust
#[test]
fn canonical_connection_items_are_re_exported() {
    let _ = phoenix_storage_surrealdb::SurrealEndpoint::Remote { url: "ws://127.0.0.1:8000".into() };
    assert_eq!(phoenix_storage_surrealdb::DEFAULT_NAMESPACE, "phoenix");
    assert_eq!(phoenix_storage_surrealdb::TEST_SURREAL_NAMESPACE, "phoenix_test");
}
```

- [ ] **Step 2: Run it and see it fail** (one or more items not re-exported)

Run: `cargo test -p phoenix-storage-surrealdb canonical_connection_items_are_re_exported -j 1`

- [ ] **Step 3: Add the missing `pub use phoenix_surreal_engine::config::{...}` lines to the facade**

- [ ] **Step 4: Run it and see it pass** with the same command.

- [ ] **Step 5: Commit**

```bash
git add crates/platform/storage/phoenix-storage-surrealdb crates/platform/storage/phoenix-storage-facade
git commit -m "feat(storage): re-export the canonical connection settings from the facade"
```

---

### Task 3: Replace the durable-storage private endpoint enum

**Files:**
- Modify: `crates/platform/durable/phoenix-durable-storage/src/backend.rs:18-29, 112-153`
- Modify: `crates/platform/durable/phoenix-durable-storage/Cargo.toml` (add `phoenix-surreal-engine.workspace = true`)
- Modify: `crates/platform/durable/phoenix-durable-plugin/src/plugin.rs:78, 193`
- Test: `crates/platform/durable/phoenix-durable-storage/src/backend.rs` inline tests

**Interfaces:**
- Consumes: `phoenix_surreal_engine::config::{SurrealEndpoint, SurrealConfig}`.
- Produces: `SurrealStorage::open(config: &SurrealConfig) -> Result<Self, StorageError>` (replaces the four-argument `open`).

- [ ] **Step 1: Write failing tests**

```rust
#[test]
fn local_endpoints_are_rejected_for_client_connections() {
    let config = SurrealConfig { endpoint: SurrealEndpoint::Local { path: "phoenix.surrealdb".into() }, ..test_config() };
    assert!(SurrealStorage::validate(&config).is_err());
}

#[test]
fn remote_endpoint_url_is_preserved() {
    let config = test_config();
    assert_eq!(config.endpoint.as_url(), "ws://127.0.0.1:8000");
}
```

- [ ] **Step 2: Run and see them fail**

Run: `cargo test -p phoenix-durable-storage --lib -j 1`

- [ ] **Step 3: Delete the local enum and consume the canonical config**

Replace `pub enum SurrealEndpoint { Remote { url: String } }` with `pub use phoenix_surreal_engine::config::SurrealEndpoint;`, add `SurrealStorage::validate(&SurrealConfig)` that rejects `Local` with `StorageError::Backend("the durable store needs an external SurrealDB server; local datastores are not supported".into())`, and change `open`/`open_with_credentials` to take `&SurrealConfig`. Keep the durable schema DDL.

- [ ] **Step 4: Update the plugin call site** (`phoenix-durable-plugin/src/plugin.rs`) to build a `SurrealConfig` from the engine settings and call the new `open`.

- [ ] **Step 5: Run the crate tests**

Run: `cargo test -p phoenix-durable-storage -p phoenix-durable-plugin -j 1`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/platform/durable
git commit -m "refactor(durable): consume the canonical SurrealDB connection settings"
```

---

### Task 4: Replace Letta's private endpoint and config types

**Files:**
- Modify: `crates/plugins/memory/phoenix-memory-letta/src/letta/config.rs:1-60`
- Modify: `crates/plugins/memory/phoenix-memory-letta/src/letta/engine.rs:30-60, 230-250`
- Modify: `crates/plugins/memory/phoenix-memory-letta/Cargo.toml`
- Test: inline tests in `config.rs`

**Interfaces:**
- Consumes: canonical `SurrealEndpoint`, `SurrealConfig`, `DEFAULT_NAMESPACE`, `DEFAULT_DATABASE`.
- Produces: `pub use phoenix_surreal_engine::config::SurrealConfig;` (delete the local struct), `LettaEngine::open(&SurrealConfig)`.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn letta_rejects_a_local_endpoint() {
    let config = SurrealConfig { endpoint: SurrealEndpoint::Local { path: "phoenix.surrealdb".into() }, ..SurrealConfig::for_test() };
    assert!(LettaEngine::validate(&config).is_err());
}
```

- [ ] **Step 2: Run and see it fail**

Run: `cargo test -p phoenix-memory-letta --lib -j 1`

- [ ] **Step 3: Delete the local `SurrealEndpoint`/`SurrealConfig` and the `surrealkv://` mapping; re-export the canonical ones and validate `Local` out.**

- [ ] **Step 4: Run the crate tests**

Run: `cargo test -p phoenix-memory-letta --lib -j 1`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/plugins/memory/phoenix-memory-letta
git commit -m "refactor(memory): use the canonical SurrealDB settings in the Letta layer"
```

---

### Task 5: Remove the subagent namespace constants

**Files:**
- Modify: `crates/plugins/delegation/phoenix-subagents/src/surreal_store.rs:14-34`
- Test: inline test in the same file

**Interfaces:**
- Consumes: `phoenix_surreal_engine::config::{DEFAULT_NAMESPACE, DEFAULT_DATABASE}`.
- Produces: `SurrealSubagentStore::connect(endpoint: &str)` using the canonical namespace/database.

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn subagent_store_uses_canonical_identity() {
    assert_eq!(NAMESPACE, phoenix_surreal_engine::config::DEFAULT_NAMESPACE);
    assert_eq!(DATABASE, phoenix_surreal_engine::config::DEFAULT_DATABASE);
}
```

- [ ] **Step 2: Run and see it fail** (`phoenix-surreal-engine` not a dependency).

Run: `cargo test -p phoenix-subagents --lib subagent_store_uses_canonical_identity -j 1`

- [ ] **Step 3: Add the dependency and replace the constants with re-uses of the canonical ones** (keep the names local only if other modules import them).

- [ ] **Step 4: Run and see it pass.**

- [ ] **Step 5: Commit**

```bash
git add crates/plugins/delegation/phoenix-subagents
git commit -m "refactor(subagents): use the canonical SurrealDB namespace constants"
```

---

### Task 6: Reconcile the two swarm database names

**Files:**
- Modify: `crates/plugins/delegation/phoenix-swarm/src/storage/surrealdb.rs:15`
- Modify: `crates/plugins/delegation/phoenix-swarm/src/swarms/store/surrealdb.rs:16`
- Test: inline test in a new `crates/plugins/delegation/phoenix-swarm/src/storage/identity.rs`

**Interfaces:**
- Produces: `pub const SWARM_NAMESPACE: &str = "phoenix";`, `pub const SWARM_STORAGE_DATABASE: &str = "swarm";`, `pub const SWARM_SERVICE_DATABASE: &str = "swarms";` **only if** the investigation shows they must differ; otherwise one `SWARM_DATABASE` constant.

- [ ] **Step 1: Investigate both stores** (grep their table names and callers) and record in the test which database each uses and why. If they serve different tables, the test asserts distinct constants with comments; if not, it asserts one shared constant.
- [ ] **Step 2: Write the failing test** asserting the chosen identity.
- [ ] **Step 3: Implement the constants module and replace both literals.**
- [ ] **Step 4: Run** `cargo test -p phoenix-swarm --lib -j 1` and confirm PASS.
- [ ] **Step 5: Commit**

```bash
git add crates/plugins/delegation/phoenix-swarm
git commit -m "refactor(swarm): name the database identity in one place"
```

---

### Task 7: Use the canonical test namespace in superagent tests

**Files:**
- Modify: `crates/plugins/proactive/phoenix-superagent/src/realtime.rs:299-303` (`#[cfg(test)]` only)

- [ ] **Step 1: Replace the `"phoenix_test"` literal with `phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE`** (add the dev-dependency if needed).
- [ ] **Step 2: Run** `cargo test -p phoenix-superagent --lib realtime -j 1` and confirm PASS.
- [ ] **Step 3: Commit**

```bash
git add crates/plugins/proactive/phoenix-superagent
git commit -m "test(superagent): use the canonical isolated test namespace"
```

---

### Task 8: Add an architecture gate for direct SurrealDB connects

**Files:**
- Modify: `crates/kernel/phoenix-arch-tests/` (add `tests/surreal_connection_owner.rs` or the established gate file structure)
- Test: the new gate itself, run against a deliberate violation

**Interfaces:**
- Produces: a test that scans `crates/**/*.rs` for `surrealdb::engine::any::connect` and fails unless the file is `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs` (plus a documented allowlist that must be empty after Tasks 3–5).

- [ ] **Step 1: Write the failing gate** with a fixture string containing a forbidden call and assert it is reported.
- [ ] **Step 2: Run it and see it fail** on the current tree (durable/letta/etc. still connect).
- [ ] **Step 3: Implement the allowlist check.**
- [ ] **Step 4: Run** `cargo test -p phoenix-arch-tests -j 1` and confirm PASS after Tasks 3–5 are complete.
- [ ] **Step 5: Commit**

```bash
git add crates/kernel/phoenix-arch-tests
git commit -m "test(arch): only the SurrealDB engine opens client connections"
```

---

### Task 9: Centralize the isolated test-store port

**Files:**
- Modify: `config/endpoints.json` (add `"test_surreal": 18000`)
- Modify: `config/schema/endpoints.schema.json`
- Modify: `powershell/tests/Run-IsolatedDbTests.ps1` (read the port from `config/endpoints.json`, keep `PHOENIX_TEST_SURREAL_PORT` as an override)
- Test: `powershell/tests/Phoenix.Surreal.Tests.ps1` (existing module tests)

**Interfaces:**
- Produces: `config/endpoints.json` key `test_surreal`; the script resolves `PHOENIX_TEST_SURREAL_PORT` → `test_surreal` → 18000 fallback.

- [ ] **Step 1: Write the failing PowerShell test** asserting `Get-SurrealTestPort` returns 18000 from the config file and honors the env override.
- [ ] **Step 2: Run it and see it fail.**
- [ ] **Step 3: Implement the resolver and replace the literal in the script.**
- [ ] **Step 4: Run** the PowerShell test and `powershell -File tests/qa-gates/gate_self_test.ps1`.
- [ ] **Step 5: Commit**

```bash
git add config/endpoints.json config/schema/endpoints.schema.json powershell/tests
git commit -m "chore(config): own the isolated test-store port in endpoints.json"
```

---

### Task 10: Update the operator and architecture documentation

**Files:**
- Modify: `phoenix.toml.example` `[database.surreal]` comments
- Modify: `docs/architecture/SURREALDB_ARCHITECTURE.md` (connection lifecycle + tenancy rows)
- Modify: `docs/ARCHITECTURE.md` §2 authority map
- Modify: `docs/PROJECT_FACTS.json` `count_semantics` only if a count changes

- [ ] **Step 1: Document** `PHOENIX_SURREAL_ENDPOINT`, `PHOENIX_SURREAL_USERNAME/PASSWORD`, namespace/database defaults, and `PHOENIX_TEST_SURREAL_ENDPOINT` in one place, with the canonical owner named as `phoenix-surreal-engine`.
- [ ] **Step 2: Run** `node scripts/docs/check-docs.mjs` and `node scripts/docs/generate-facts.mjs --check`; fix any stale version/count claim.
- [ ] **Step 3: Commit**

```bash
git add phoenix.toml.example docs
git commit -m "docs: record the SurrealDB connection authority"
```

---

### Task 11: Full verification

- [ ] **Step 1: Run the workspace gates**

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check --workspace --all-targets -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci --workspace --locked -j 1"
cargo test --workspace --doc --locked -j 1
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps -j 1
node scripts/docs/check-docs.mjs
```

- [ ] **Step 2: Report** the exact command, feature set, target and exit code for each; note any configuration that could not be run.
- [ ] **Step 3: Squash nothing.** Keep one commit per task.
