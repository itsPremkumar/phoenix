# SurrealDB 4.0.1 refresh + old-thing audit

## Context

You asked for the latest full SurrealDB 4.x as Phoenix's single major database and an audit for anything old still around. Findings: the workspace already runs SurrealDB 4.0.0 (Nov 3); **4.0.1 is the latest** (crates.io, Nov 9). 4.0.1 fixes a 4.0.0 regression where `WHERE field = $param` **stopped using indexes** when params are computed at runtime — Phoenix binds `$owner`/`$workspace` params in every scoped query, so this matters. It also makes indexless `<|K,EF|>` KNN error instead of returning nothing (all Phoenix KNN queries are HNSW-index-served — verified safe). Audit found one real old thing: `phoenix-brain-agent` still pins the 3.x line, plus stale version claims in three docs. Memory roadmap plays (LIVE SELECT, PERMISSIONS, etc.) are explicitly out of scope this round per your choice.

## Changes

1. **Root `Cargo.toml:284`** — `surrealdb = { version = "=4.0.0", ... }` → `"=4.0.1"`; keep `default-features = false` and features `["kv-surrealkv", "kv-mem", "protocol-ws", "rustls", "parse", "cjk"]` unchanged. The `[profile.release.package]` overrides for `surrealdb` / `surrealdb-engine-local` stay (same package names in 4.0.1).

2. **Lockfile** — `cargo update -p surrealdb` (with `CARGO_TARGET_DIR` env set); moves the whole internal 4.0.0 family (`surrealdb-core`, `-catalog`, `-cnf`, `-datastore`, `-engine-local`, `-expr`, `-iam`, `-idx`, …) to 4.0.1. `surrealdb-diskann 0.61.0` stays unless required.

3. **`crates/experimental/phoenix-brain-agent/Cargo.toml:110`** — the old thing: `surrealdb = "3.3.4"` → `"4.0.1"` (same feature list). Its own comment says the version must match the storage engine "so cargo unifies to one build" — currently false. Note: brain-agent is not a workspace member and nothing in the main graph references it (verified), so this cannot affect platform builds. Also add `"crates/experimental/phoenix-brain-agent"` to root `[workspace] exclude` so the standalone crate is buildable/checkable. Time-box a standalone `cargo check --manifest-path` — if it breaks on 3.x-only APIs, keep the pin and report the breakage list; do not fix brain-agent engine code in this change set.

4. **Doc truth-up (version tokens only)**
   - `docs/AGENTIC_MEMORY_COMPLETE_IMPLEMENTATION_PLAN.md:4,29` and `docs/AGENTIC_MEMORY_PHASE2_IMPLEMENTATION_PLAN.md:4` — `=4.0.0` → `=4.0.1`.
   - `docs/EVERYTHING_PLUGIN_ARCHITECTURE_V2.md:37,310` — stale "workspace pins =3.3.5 / subagents declares 3.3.4" skew claim → current reality (workspace pins =4.0.1; subagents/swarm use workspace-optional dep).
   - `docs/SURREALDB4_FEATURES_INTEGRATION_PLAN.md:147` — "re-pin =4.0.0" → "=4.0.1".

5. **Left alone** — `crates/storage-surrealdb/src/compat/` transitional facade (known remaining old thing; removal needs its own task scope) and your unrelated modified `phoenix-agent-types/src/platform/dirs.rs`.

## Verification

- `cargo check` (shared target dir env): `-p phoenix-storage-surrealdb` plus every direct `surrealdb`-crate user: `-p phoenix-memory -p phoenix-superagent -p phoenix-graph-engine -p phoenix-rig-agent -p phoenix-swarm -p phoenix-subagents -p phoenix-evolution -p phoenix-cli -p phoenix-api`.
- `cargo test -p phoenix-storage-surrealdb` — recall/substrate/memory repository tests exercise HNSW `<|128,256|>` + BM25 queries against 4.0.1 and will catch the new indexless-KNN error behavior if any query were un-served.
- `cargo test -p phoenix-memory`, `cargo clippy -p phoenix-storage-surrealdb --all-targets`.
- Live path: temp `PHOENIX_HOME`, boot the CLI server, confirm the SurrealKV datastore file is created, schema + engine marker writes succeed, and one hybrid recall runs through the runtime. No concurrent opens of the same SurrealKV file (known lock quirk).
- Data compat: existing on-disk data was created by 4.0.0 → 4.0.1 opens it directly (patch release; no datastore migration, no COMPATIBILITY action).

## Non-goals (stay on the roadmap)

Plays 2/3/4/8 from `docs/SURREALDB4_FEATURES_INTEGRATION_PLAN.md` (LIVE SELECT SSE, changefeed wakeups, in-DB PERMISSIONS, native Agent Memory tier), DiskANN option, MCP surface, `compat/` facade removal. Note: SurrealDB's "Agent Memory" product is a server-side REST/MCP/Python/TS layer — not adoptable in the embedded Rust engine; Phoenix's provenance/temporal/hybrid recall in `phoenix-storage-surrealdb` + `phoenix-memory` is already the native equivalent. No commits unless you ask.

Sources: [crates.io/surrealdb](https://crates.io/crates/surrealdb), [4.0 release notes](https://surrealdb.com/releases/4.0), [Agent Memory announcement](https://surrealdb.com/blog/introducing-surrealdb-agent-memory)