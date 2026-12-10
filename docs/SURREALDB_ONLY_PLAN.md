# SURREALDB-ONLY STORAGE — cross-verification audit & completion plan

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**User rule:** SurrealDB 4.0.1 (latest) is the ONLY store for all AI-agent state. Files are
allowed ONLY for: small config / LLM-model config / env / keys, and content assets like
`SOUL.md` / skills / themes (markdown + JSON templates). No SQL/MySQL/IndexedDB/local-disk
data stores anywhere. Cross-verify what already moved; plan the remainder.

---

## 1. Cross-verification result (this branch, audited 2026-11-17)

### ✅ VERIFIED CLEAN — nothing else exists
| Layer | Check | Result |
|---|---|---|
| Compiled dependencies | `Cargo.lock` scan for rusqlite/sqlx/mysql/postgres/mongodb/redis/sled/rocksdb/indxdb/tikv/lmdb/heed/redb/diesel/sea-orm/libsql | **ZERO — no other database engine is compiled anywhere** |
| Declared deps | every member `Cargo.toml` | **ZERO declarations** |
| Source usage | `use <other-db-crate>` across all 2,798 files | **ZERO** (only matches are test *strings*: "use rocksdb" as sample text) |
| Tier-1 dormant crates (session-format, spill, todo, settings, session-insight, message-history) | production `fs::write`/`File::create` | **ZERO file persistence** — dormant code, no files touched |
| Frontend | `history-store.ts` | **in-memory only by explicit design** — "SurrealDB on the server is the sole durable store"; no indexedDB/localStorage writes (the `DB_NAME` const is a vestigial unused name) |
| Frontend localStorage | 2 files | UI *preferences* only (settings section, delegation choice) — allowed |
| Disk writes in production code | census | **config files only**: `phoenix.toml`, `llm.yaml`, `keys.toml`, `.env`, `commands.toml` — exactly the user's allowed set |
| MD/JSON assets | `SOUL.md`, `USER.md`, skills `SKILL.md`, themes, reference templates | content assets — allowed set |
| The data itself | platform store | 100% SurrealDB 4.0.1 via the supervised `surreal.exe` server (ws://127.0.0.1:8000) serving the shared `phoenix.surrealdb/` directory — verified across the 2026-11-11/12 sessions (69-probe capabilities, 305 memory tests, cross-process persistence) |

### ⚠️ THE 4 REMNANTS (found by the exhaustive second sweep)
| # | Finding | Why it matters |
|---|---|---|
| **M1** | `SurrealEndpoint::default()` = `Local { path: "phoenix.surrealdb" }` (config.rs:134) | a fresh install **without** phoenix.toml opens the local SurrealKV file directly — bypassing the shared server and risking the SurrealKV single-process lock (the documented hazard that motivated the shared `surreal.exe` in the first place) |
| **M2** | `phoenix exec --ephemeral` creates a per-run **temp SurrealKV file on disk** (ops/exec.rs:312) | throwaway state lands on local disk + needs cleanup; `mem://` (pure in-memory, still SurrealDB) is strictly better for ephemeral runs |
| **M3** | `phoenix-durable-plugin/src/plugin.rs:54` defaults a plugin-local durable store to `Local` | plugin-local stores bypass the shared server (same lock-hazard class as M1) |
| **M4** | **`phoenix-workflow` named fleets are stored as TOML FILES** (`named_fleet.rs:172,442` — `{name}.toml` in a `fleets/` dir; `fleet_snapshot.rs` parses them) | a genuine file-based STATE store — but DORMANT: phoenix-workflow is Tier-1 (not in the phoenix-cli binary graph) and its engine is a documented mock. Migrate fleets to a `workflow_fleet` table when the workflow engine goes live |

### 📁 Designed file-WRITING features (not data stores — operational/tool outputs, each by design)
| Feature | Files | Class |
|---|---|---|
| git shadow checkpoints (`checkpoint/mod.rs`) | workspace `.git` shadow repos | versioning feature — file-backed by design |
| spill tool (`phoenix-tools/src/spill.rs`) | spilled-context artifacts | agent-produced artifact output |
| documents / pdf / docx / xlsx generation (`phoenix-documents`, MCP computercontroller) | generated documents | tool output |
| voice TTS audio, OCR temp images | media temp files | tool output |
| browser profile setup (`phoenix-browser/setup.rs`) | browser user dirs | operational |
| filesystem/bash tools (`phoenix-filesystem`, `phoenix-bash`) | whatever the agent is told to write | THE file-access feature itself |
| agent-telemetry `telemetry.jsonl` sink (rotated) | telemetry LOGS | log output (dormant crate, Tier-1) |
| daemon IPC (`agent-types/platform/transport.rs`) | named pipes under %TEMP% | IPC transport, not storage |
| backup/export (`workspace/backup.rs`, `results.jsonl` API route) | user-requested exports | export artifacts |
| skills library (`phoenix-skills`), recipes templates (`phoenix-recipes`), lane registry | MD/TOML content assets + configs | the user's ALLOWED set (MD/config assets) |

### 📋 Documented design decisions (already correct — no action unless you choose)

### 📋 Documented design decisions (already correct — no action unless you choose)
- **`mem://` ephemeral stores** (6 sites: swarm ×2, superagent realtime, working-memory scratchpad, MCP scratchpad, durable-storage option): in-memory SurrealDB caches, deliberate ephemeral design — still "SurrealDB only". OPTIONAL upgrade: route through the shared server with TTL-scoped tables if you ever want them durable.
- **brain-agent** (workspace-excluded, not compiled): its `surrealkv://` direct connect + old SQLite-semantics shim are dormant dead code; the already-planned Wave-2d port is the finisher. Zero effect on the running platform.

## 2. Implementation plan (4 changes, one commit each, compile-gated)

### M1 — server-first default endpoint
- `SurrealEndpoint::default()` → `Server("ws://127.0.0.1:8000")` semantics (keep the enum
  variant shape; flip the DEFAULT + the doc comment).
- The CLI already supervises the sidecar `surreal.exe` (`server/store.rs` + `surreal_sidecar.rs`)
  — the default now assumes it, which matches how every real deployment runs.
- Update config tests (they currently assert the Local default).
- Risk: a user relying on zero-config local-file mode changes behavior → they already have
  the server; the sidecar auto-start covers them. Gate: config tests + `doctor`.

### M2 — ephemeral exec uses the in-memory engine
- `ops/exec.rs` ephemeral branch: `SurrealEndpoint::Local { temp_dir }` → `Memory`.
- Deletes the temp-dir creation + cleanup path for that mode; `--ephemeral` keeps working
  identically (isolated throwaway state) with zero disk footprint.

### M3 — plugin-local durable store follows the server default
- Inspect `phoenix-durable-plugin` context; flip its default to the shared server endpoint
  (same reasoning as M1). If a plugin-local file is genuinely required for isolation, gate
  it behind an explicit config choice instead of a default.

### M4 — workflow fleets → SurrealDB (dormant crate, plan now / execute with the workflow engine)
- Define `workflow_fleet` + `workflow_fleet_member` tables (mirroring the TOML schema in
  `named_fleet.rs`), a `FleetRepository` on the standard store, and keep the TOML
  loader as an IMPORT path (one-time migration of existing fleet files).
- phoenix-workflow is Tier-1 (not compiled into the binary), so this lands whenever the
  workflow engine activation happens — the plan is recorded now so the file store never
  goes live.

## 3. Verification gates (after M1–M3)
```
config unit tests (default-endpoint assertions updated)
cargo check -p phoenix-cli -p phoenix-durable-plugin -j 1   (one invocation)
phoenix doctor            → 0 Fail
phoenix serve             → /api/health 200 (sidecar supervises the shared store)
phoenix exec "<prompt>" --ephemeral → completes with zero new files in %TEMP%
phoenix capabilities      → store/memory/thread probes green
restart persistence       → exec-created thread still readable after gateway restart
```

## 4. Bottom line
The user's migration is **already ~complete and verifiably clean**: no other database
engine exists anywhere in the dependency graph or source, no production data-file store
exists, the frontend keeps no durable data, and the file surface is exactly the allowed
set (config/env/keys + MD/JSON content assets). M1–M3 close the last three
direct-local-file paths so **every connection goes through the standard SurrealDB 4.0.1
server** — completing "one store for everything" with zero functionality removed.
