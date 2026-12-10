# Phoenix — Merge Defect Fix Report

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


This report records the compile-blocking defects found after merging
`optimize/code-and-build` into `main` (merge commit `f368272`) and the fixes
applied so `cargo check --workspace --all-targets -j 1` passes.

All fixes preserve features. No application functionality was removed.

## Fixes applied

### 1. `phoenix-agent-ai` — OAuth helper path + trait imports
- `providers/anthropic/mod.rs`, `providers/openai_completions/mod.rs`:
  `super::http_util::cache_control_json(...)` -> `crate::oauth::http_util::cache_control_json(...)`
  (the W2 dedup moved `http_util.rs` into `src/oauth/`).
- `oauth/http_util.rs`: added `use tokio::io::{AsyncReadExt, AsyncWriteExt};`
  so `TcpStream::write_all`/`read` resolve.

### 2. `phoenix-code-mode` — Boa fuzz feature
- `Cargo.toml`: re-added `features = ["fuzz"]` to `boa_engine`.
  `ContextBuilder::instructions_remaining()` is gated behind that feature.

### 3. `phoenix-tools` — code_mode binding scope
- `src/lib.rs`: bound `let code_mode = clamped_code_mode(config);` at function
  scope so the `Ok(Self { code_mode, ... })` struct literal resolves regardless
  of the feature-gated block that also uses it.

### 4. `phoenix-swarm` — three merge artifacts
- `src/types.rs`: moved `now_rfc3339()` out of the `impl SwarmEvent` block;
  it is now a module-level `pub(crate) fn`.
- `src/storage/surrealdb.rs`, `src/swarms/store/surrealdb.rs`: imported
  `crate::storage::surreal_common::SchemaVersionRecord`.
- `src/storage/surreal_common.rs`: added `Serialize` derive (and `use serde::Serialize;`)
  to `SchemaVersionRecord` — `upsert()` requires `Serialize`, the opt branch
  only derived `Deserialize`.

### 5. `phoenix-api` — `company` module name collision
- `src/routes/mod.rs`: removed `company` from `pub use self::company::{...}`.
  The reorg added `pub mod company;`, which collided with re-exporting the
  inner `company::company` submodule under the same name. The inner module
  remains reachable as `routes::company::company`.

### 6. `swiftide-indexing` (vendored) — upstream test feature
- `vendor/swiftide-indexing/Cargo.toml`: enabled `features = ["test-utils"]`
  on the `swiftide-core` path dependency. Upstream's own unit tests use the
  `Mock*` types that `swiftide-core` generates behind that feature; without
  it `cargo check --all-targets` fails with 55 unresolved-import errors.
  (Enabling this feature only affects the vendored crate's test target.)

### 7. `phoenix-lane` — misplaced impl items + missing dependency
- `src/registry.rs`: the `LaneStateBackend` trait, its `static OnceLock`s and
  helper functions had been inserted *inside* `impl LaneRegistry` (a merge
  artifact). Closed the impl before them and reopened it before `save()`.
- `Cargo.toml`: added `phoenix-core = { path = "../../../kernel/phoenix-core" }`
  because `LaneRecord::new_id()` calls `phoenix_core::ids::short_id()`.

### 8. `phoenix-rig-agent` — in-memory test engine
- `Cargo.toml`: added a dev-dependency on `surrealdb` with `features = ["kv-mem"]`.
  The vector-store tests use `surrealdb::engine::local::Mem`; normal builds stay
  external-DB / `protocol-ws` only.

### 9. Earlier structural fixes (already in the working tree before this pass)
- Removed duplicate `thiserror` dependency, duplicate `pub mod ids;`.
- `forward_scoped_to!` macro: `$trait:ty` -> `$trait:path`.
- Added `short_id` to `phoenix-core::ids`.
- Fixed duplicate route `/api/bots/roster`, `/api/recipes/{name}` -> `{slug}`,
  `/v1/models`, workspace roots, `CommandExt` import, Arc double-wrap.
- Repaired 14 store fragment files missing `impl Store {`.

## Verification

- Gate: `cargo check --workspace --all-targets -j 1` (run with `-j 1` due to
  ~5.9 GB RAM and a short target dir `$env:PHOENIX_TARGET_DIR` to avoid command-line overflow).
- Logs: `.tmp\check_mergeN.err.log` (N = 5..15).
- Final release build and runtime verification are tracked in the main
  optimization ledger / are performed after this check passes.
