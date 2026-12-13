# Database Configuration Surface Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One simple, documented, production-grade configuration surface for the SurrealDB connection: endpoint, namespace, database, credentials and tuning set in one operator block, with every value owned by exactly one authority and validated before a connection opens.

**Architecture:** `phoenix.toml` `[database.surreal]` is the operator surface. `phoenix-surreal-engine` owns the typed settings (`SurrealConfig`, `DatabaseSettings`, `ConnectionTuning`) and validates them. `config/endpoints.json` owns topology (host + ports), `config/versions.json` owns the server version, `.env` owns secret values, and `phoenix-config` maps the TOML block into the engine types. Every other subsystem consumes the engine settings instead of redefining them (see `2026-12-13-surreal-connection-centralization.md`).

**Tech Stack:** Rust 1.99.1 workspace, `surrealdb = "=4.1.0"` external server over `ws://`/`wss://`, `phoenix-config` TOML loader, PowerShell QA gates, Node docs checks.

**Spec:** [`docs/architecture/SURREALDB_ARCHITECTURE.md`](../../architecture/SURREALDB_ARCHITECTURE.md), [`docs/user/CONFIGURATION.md`](../../user/CONFIGURATION.md), [`docs/ARCHITECTURE.md`](../../ARCHITECTURE.md) §2.

## Global Constraints

- SurrealDB is always an external server; no embedded engine, no `mem://`.
- Secrets are references (`env:NAME` / `file:PATH`), never values in tracked files.
- No `unwrap()`/`expect()`/`panic!` in production paths; no new lint suppressions.
- `[lints] workspace = true` in touched crates.
- Every cargo command uses `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.
- Existing field names and defaults are preserved unless a task says otherwise; renames need aliases and a deprecation note.
- Live operator config is read-only; propose patches instead.

## Review Focus

- A non-loopback endpoint without `wss://` and credentials must be refused with an actionable error.
- Inline credentials, query strings or fragments inside `endpoint` must be refused so a password never lands in a URL or log.
- `path` and `endpoint` together must be a hard error, never a silent winner.
- `Debug` of any settings object must never print a password.
- An unset `PHOENIX_TEST_SURREAL_ENDPOINT` in a DB test must be an actionable error, never a fallback to the production namespace.

---

## Current state (verified)

Operator block today (`phoenix.toml.example` `[database.surreal]`):

| Field | Default | Notes |
|---|---|---|
| `namespace` | `phoenix` | One per installation |
| `database` | `phoenix` | One per installation |
| `endpoint` | derived `ws://<host>:<surreal>` | XOR `path` |
| `path` | none | Server data dir for the CLI-supervised external server |
| `username` | none | |
| `password` | none | Must be a secret reference |
| `tuning` | `ConnectionTuning::default()` | Not currently exposed in the template |

Engine types: `SurrealConfig { endpoint, namespace, database, username, password, tuning }` and `ConnectionTuning` with 15 validated fields (`query_timeout_ms` 30 000, `slow_query_threshold_ms` 1 000, `health_check_timeout_ms` 500, `connect_attempts_local` 6, `connect_attempts_remote` 20, retry 100→1 000 ms, `max_conflict_attempts` 4, `live_open_timeout_ms` 10 000, `live_reconnect_attempts` 6, `websocket_max_message_bytes` 64 MiB, retention 90/365 days, `prune_max_per_table` 10 000).

Environment overrides already resolved by the engine/loader: `PHOENIX_SURREAL_ENDPOINT`, `PHOENIX_SURREAL_PATH`, `PHOENIX_SURREAL_NAMESPACE`, `PHOENIX_SURREAL_DATABASE`, `PHOENIX_SURREAL_USERNAME`, `PHOENIX_SURREAL_PASSWORD`, `PHOENIX_ENDPOINTS_FILE`; tests use `PHOENIX_TEST_SURREAL_ENDPOINT` and `test_surreal`.

Where each fact lives:

| Fact | Owner |
|---|---|
| Host, API/dev/SurrealDB/Ollama/LM Studio/vLLM/peer-hints/OTLP/test ports | `config/endpoints.json` |
| SurrealDB binary version | `config/versions.json` |
| Endpoint, namespace, database, credentials, tuning | `phoenix.toml` `[database.surreal]` |
| Secret values | `.env` (gitignored) |
| Model selection | `operator.toml` (unrelated to the database) |

---

### Task 1: Document and validate the complete operator block

**Files:**
- Modify: `phoenix.toml.example` `[database.surreal]`
- Modify: `docs/user/CONFIGURATION.md`, `docs/architecture/SURREALDB_ARCHITECTURE.md`
- Test: `crates/kernel/phoenix-config` parse tests (inline)

**Interfaces:**
- Consumes: existing `[database.surreal]` fields.
- Produces: an annotated template block listing every field, its default and its XOR/secret rules.

- [ ] **Step 1: Write a failing test** that parses the shipped `phoenix.toml.example` and asserts `[database.surreal]` contains `namespace`, `database`, and that every documented key is accepted by the typed config (no unknown key).
- [ ] **Step 2: Run it** (`cargo test -p phoenix-config --lib database_settings -j 1`) and see it fail if the template or typed mapping is incomplete.
- [ ] **Step 3: Complete the template block** with all fields and comments (path XOR endpoint, credentials as references, tuning pointer).
- [ ] **Step 4: Run it** and confirm PASS.
- [ ] **Step 5: Commit** `docs(config): document the complete [database.surreal] surface`.

---

### Task 2: Expose `ConnectionTuning` through the typed configuration

**Files:**
- Modify: `crates/kernel/phoenix-config/src/lib.rs` (database settings mapping)
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/config.rs` (only if a `Deserialize` field is missing)
- Test: `crates/kernel/phoenix-config` inline tests

**Interfaces:**
- Consumes: `ConnectionTuning` (already `Deserialize` with `deny_unknown_fields`).
- Produces: `[database.surreal.tuning]` accepted from `phoenix.toml`, with `ConnectionTuning::default()` when absent and `ConnectionTuning::validate()` applied at load.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn database_tuning_is_read_from_config() {
    let config: PhoenixConfig = toml::from_str(r#"
        [database.surreal]
        endpoint = "ws://127.0.0.1:8000"
        [database.surreal.tuning]
        query_timeout_ms = 45000
        prune_max_per_table = 500
    "#).expect("parse");
    assert_eq!(config.database.surreal.tuning.query_timeout_ms, 45_000);
    assert_eq!(config.database.surreal.tuning.prune_max_per_table, 500);
}

#[test]
fn invalid_database_tuning_fails_closed() {
    let result: Result<PhoenixConfig, _> = toml::from_str(r#"
        [database.surreal]
        endpoint = "ws://127.0.0.1:8000"
        [database.surreal.tuning]
        slow_query_threshold_ms = 90000
        query_timeout_ms = 1000
    "#);
    assert!(result.is_err());
}
```

- [ ] **Step 2: Run them and see them fail** (unknown field or ignored section).
- [ ] **Step 3: Map the section and validate it** at load, keeping `deny_unknown_fields` so typos fail loudly.
- [ ] **Step 4: Run** `cargo test -p phoenix-config --lib tuning -j 1` and the crate suite.
- [ ] **Step 5: Commit** `feat(config): expose SurrealDB connection tuning`.

---

### Task 3: Make validation cover the whole connection, not just pieces

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/config.rs`
- Test: inline `#[cfg(test)]` in the same file

**Interfaces:**
- Produces: `SurrealConfig::validate(&self) -> Result<(), String>` checking URL rules, namespace/database bounds, credentials pair, and `tuning.validate()` in one call.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn remote_plaintext_without_credentials_is_rejected() {
    let config = SurrealConfig {
        endpoint: SurrealEndpoint::Remote { url: "ws://db.example.com:8000".into() },
        username: None,
        ..SurrealConfig::for_test()
    };
    assert!(config.validate().is_err());
}

#[test]
fn inline_credentials_in_the_url_are_rejected() {
    let config = SurrealConfig {
        endpoint: SurrealEndpoint::Remote { url: "ws://root:secret@127.0.0.1:8000".into() },
        ..SurrealConfig::for_test()
    };
    assert!(config.validate().is_err());
}

#[test]
fn debug_never_prints_the_password() {
    let config = SurrealConfig { password: Some("hunter2".into()), ..SurrealConfig::for_test() };
    assert!(!format!("{config:?}").contains("hunter2"));
}
```

- [ ] **Step 2: Run and see the first two fail** (the URL rules are currently only applied when constructing from `DatabaseSettings`).
- [ ] **Step 3: Move the existing rules into `validate()` and call it from `from_settings`** so no path can bypass them.
- [ ] **Step 4: Run** `cargo test -p phoenix-surreal-engine --lib config -j 1`.
- [ ] **Step 5: Commit** `fix(storage): validate the complete SurrealDB connection`.

---

### Task 4: One consumer, one settings object

**Files:**
- Execute: `docs/superpowers/plans/2026-12-13-surreal-connection-centralization.md` Tasks 1–8.

- [ ] **Step 1: Execute the sub-plan.** Do not duplicate its steps here.
- [ ] **Step 2: Return for Task 5** once it is committed.

---

### Task 5: Production guidance and examples

**Files:**
- Modify: `phoenix.toml.example` (recommended local and remote examples)
- Modify: `docs/user/CONFIGURATION.md`, `docs/architecture/SURREALDB_ARCHITECTURE.md`
- Modify: `deploy/phoenix.production.toml` (reference profile; propose, do not weaken)

- [ ] **Step 1: Add two annotated examples** to the template: loopback development and remote production (`wss://`, credentials via env references).
- [ ] **Step 2: Document the operational checklist**: external server running, `phoenix db status`, backup before migration, `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` for controlled upgrades, non-loopback requires TLS + credentials.
- [ ] **Step 3: Run** `node scripts/docs/check-docs.mjs` and `node scripts/centralization/inventory-literals.mjs --check`.
- [ ] **Step 4: Commit** `docs(config): add production database connection guidance`.

---

### Task 6: Verification

- [ ] **Step 1: Run**

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check -p phoenix-config -p phoenix-surreal-engine -j 1
cargo clippy -p phoenix-config -p phoenix-surreal-engine --all-targets -j 1 -- -D warnings
powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci -p phoenix-config -p phoenix-surreal-engine -j 1"
node scripts/docs/check-docs.mjs
```

- [ ] **Step 2: Report** each command with its exit code; no claim without output.

## Acceptance criteria

- `[database.surreal]` is the only place an operator sets endpoint, namespace, database, credentials and tuning; secrets stay in `.env`.
- Every setting is validated once in `phoenix-surreal-engine` and every consumer uses that validation.
- No subsystem defines its own endpoint enum, namespace constant or credentials field.
- `phoenix.toml.example` documents every field with its default.
- A test proves each validation rule (plaintext remote, inline credentials, XOR path/endpoint, password redaction, test namespace isolation).

## Self-review

- Spec coverage: endpoint/URL, username/password, namespace/database, tuning, topology and version authorities are each owned exactly once.
- Interfaces: Task 2 consumes Task 1's template; Task 3 produces `validate()` consumed by Task 4.
- The connection sub-plan is referenced, not duplicated.
- Review-focus items each map to a Task 2/3 test.
