# Local-Storage → SurrealDB Migration Plan (feature-mapped to SurrealDB 4.x)

Scope: move Phoenix's *durable agent data* off local disk into SurrealDB 4.0.1, using the newest features where they fit. Logs, tray scripts, service PID/lock files, config/secrets, caches, and git-shadow checkpoints are explicitly **excluded**.

## 1. Executive summary — the move list

| Local storage surface | SurrealDB 4.x feature to use | Destination | Priority |
|---|---|---|---|
| Attachment bytes stored as base64 string in `attachment.data` | **Native file buckets** (`DEFINE BUCKET ... BACKEND`, `file::put`, presigned URLs, file pointers) | `phoenix_local_files` bucket + pointer field in `attachment` | **P0** |
| Skill library files `skills/*/SKILL.md`, `.pending/*.json`, `state.json`, `.archive/` | **FULLTEXT BM25 + HNSW/DISKANN** on `skill_doc`; **UPSERT + unique index** for idempotent writes; **client-side transactions** for multi-step approve/archive | `skill_doc` (authoritative), `skill_revision`, `skill_usage`, `skill_*` tables | **P0** |
| Brain markdown `AGENTS/CODE/TOOLS/SECURITY/MEMORY/BOOT/HEARTBEAT.md` | **New `brain_doc` table** mirroring `soul_doc` (body_md, kind, scope, timestamps); computed fields for derived metadata | `brain_doc` | P1 |
| Spill text `.phoenix/spill/{run}/{call}.txt` | File bucket + blob metadata | `phoenix_local_files` bucket + new `tool_spill` table | P2 |
| Workflow fleet TOML / `.codewhale/fleet.jsonl` | `DEFINE TYPE` named enums + `REFERENCE` + client-side transactions | new `workflow_fleet`, `workflow_fleet_member` | P2 (dormant crates) |
| Souls `SOUL.md`/`USER.md` | already migrated to `soul_doc` | `soul_doc` | fix kind mismatch only |
| Prompt templates (compiled-in `include_str!`) | `prompt_template` table (BM25) | `prompt_template` | P3 (assets, optional) |

**Already in SurrealDB — no migration:** preferences (`operator_pref`), memories (`memory_*`, ~30 tables), artifact lineage (`artifact_lineage`, `file_write_intent`, `thread_artifact`), prompt history (`prompt_history`), read cursors (`read_cursor`), soul docs (`soul_doc`), skill docs (`skill_doc` schema exists but file library still authoritative), workflow checkpoints (`WorkflowCheckpoint` rows).

---

## 2. Feature → source mapping (why each 4.x feature is chosen)

| SurrealDB 4.x feature | Applies to | Concrete benefit |
|---|---|---|
| **Stable file buckets** (`DEFINE BUCKET` no experimental flag, presigned URLs, `/bucket` HTTP routes) | Attachments, spill, artifacts | Replaces base64-in-row and custom `fs::write` with native blob storage; no encode/decode CPU cost; bytes queryable by file pointer. |
| **UPSERT + unique index** | Skill migration, attachment metadata | Idempotent migration: re-running a migration writes once, no duplicate rows. |
| **`ALTER FIELD ... MIGRATE EXISTING ROWS AS <name> USING <expr> FALLBACK <v>`** | `attachment.data` → pointer, skill state conversion | Named, one-time, re-runnable conversion of existing rows — safe for a live DB. |
| **Client-side transactions** (begin → add → commit in Rust) | Skill approve/archive, attachment+metadata writes | Multi-step file + row operations stay ACID while the logic lives in Rust. |
| **FULLTEXT BM25 + HNSW/DiskANN** | `skill_doc` (already defined at `schema/mod.rs:4273-4288`) | Skills become searchable by keyword and meaning instead of directory-scanning files. |
| **`REFERENCE` / `MATERIALIZE INTO`** | skill → revision/usage, brain_doc → soul | Back-links become one field read; no reverse queries. |
| **`DEFINE TYPE` named types** | fleet states, skill tiers, brain kinds | One place for enums/constraints instead of repeated string asserts. |
| **Computed fields (`COMPUTED`)** | derived metadata (size, kind labels, expiry) | No drift between Rust-computed and DB-stored values. |
| **Shaped results / query tracing** | migration verification | Smaller migration output, inspect relation traversals. |
| **`SURREAL_MEMORY_LIMIT`** | all migration queries | 4.0 spills large conversions to disk — already set to 1 GiB on this server. |

---

## 3. Detailed migration plan per surface

### P0-1. Attachments: base64 string → durable file bucket

**Current:** `crates/platform/storage/phoenix-storage-surrealdb/src/attachment_store/surreal_store.rs:14-31,79-125` — `attachment.data` is a **base64 string**; `tags_json` a string. Custom `fs`-based store also exists.

**Critical finding:** the bucket is defined as `DEFINE BUCKET ... BACKEND "memory"` (`schema/mod.rs:3655`) — **non-durable**. Must change to a durable backend first.

**Steps:**
1. Change bucket backend `"memory"` → `"global://<durable-path>"` (or a disk-backed path) in `schema/mod.rs:3655` and `bucket_store.rs:36-64`.
2. Add a nullable `file_ref` field to `attachment` (`option<string>`) with `ALTER FIELD ... MIGRATE EXISTING ROWS` — a named migration that reads base64 `data`, writes bytes via `file::put`, stores the pointer, then clears `data`.
3. Switch `upload()`/`resolve()` to `bucket_store.rs` API (`file::put(type::file(...), bytes)`, `f"bucket:/path".get()`).
4. Keep `data` column temporarily as a rollback path; drop after verification.

**Verification:** upload a test file → restart DB → resolve bytes; count rows unchanged; no base64 growth.

### P0-2. Skills: file library → `skill_doc` authoritative

**Current:** `crates/plugins/tools/phoenix-skills/src/library.rs:170-204` writes `SKILL.md`; `:259-298` writes `.pending/{uuid}.json` envelopes; `:448-518` archive/approve; `:651-653` atomic writes. Root dirs `.../phoenix-skills/src/lib.rs:431-451`.

**Destination:** `skill_doc` (`schema/mod.rs:4273-4288`, columns `body_md`, `source_hash`, embedding with BM25 + DISKANN), plus `skill`, `skill_tier`, `skill_revision`, `skill_usage`, `skill_pin`, `skill_proposal`.

**Steps:**
1. Write an import command that walks every skill dir, reads `SKILL.md` + `state.json`, and `UPSERT`s into `skill_doc` + `skill` using a unique index on `(owner_id, name)`.
2. Make repository reads (`unification.rs:161-247,485-499`) the authoritative path; keep `library.rs` as import/export only.
3. Convert `.pending/*.json` proposals → `skill_proposal` rows via client-side transaction.
4. Convert `.archive/` → `skill_revision` entries.
5. Keep the filesystem library as a one-way import seed; stop writing on skill create/update.

**Verification:** skill count matches files imported; semantic search over `skill_doc` returns expected skills; no new `SKILL.md` writes after a skill update.

### P1. Brain markdown → `brain_doc`

**Current:** `phoenix-memory/src/brain/mod.rs:15-24,608-629` seeds/writes 7 non-soul `.md` files under `<home>/brain/`; `brain/safety.rs:111-158` backs up/rotates them. `SOUL.md`/`USER.md` already go to `soul_doc` (`mod.rs:604-606,631-684`).

**Steps:**
1. Define `brain_doc` table mirroring `soul_doc` (`body_md`, `kind`, `scope`, timestamps).
2. Import the 7 markdown bodies as rows; make `seed_templates()` read from DB with a file fallback.
3. Remove the file backup/rotation logic — DB handles history.

**Note:** fix the existing mismatch — `seed_souls_to_surreal()` writes kind `"agent"` (`mod.rs:641`) but the `soul_doc` ASSERT allows only `['soul','user']` (`schema/mod.rs:4295`).

### P2. Spill files → bucket

**Current:** `phoenix-tools/src/spill.rs:5,38-88` — `.phoenix/spill/{run_id}/{call_id}.txt` UTF-8 text ~44 KB each.

**Steps:** bucket pointer + new `tool_spill` table; migrate with the same `MIGRATE EXISTING ROWS` pattern. Low priority.

### P2. Workflow fleets → `workflow_fleet`

**Current:** `phoenix-workflow/src/named_fleet.rs:167-185,437-469` TOML files; `phoenix-lane/src/control.rs:439-444` `.codewhale/fleet.jsonl`. Both crates are dormant/Tier-1 (M4 of `SURREALDB_ONLY_PLAN.md`). Migrate when activated; keep TOML as import path.

---

## 4. Safe migration workflow (apply to every surface)

1. **Backup** — already done: `C:\Users\PREM KUMAR\AppData\Roaming\phoenix\backups\phoenix-before-storage-20261121-193632.surql`.
2. **Dry run** — run the migration against a *copy* of the datastore namespace first; `EXPLAIN` the conversion queries.
3. **Named migration** — always use `ALTER FIELD ... MIGRATE EXISTING ROWS AS <unique-name> ...` so it runs once and is re-runnable.
4. **Idempotent writes** — `UPSERT` with unique index, so retries don't duplicate.
5. **Verify counts** — record counts per table before/after; sample byte-for-byte content comparison for blobs.
6. **Rollback** — keep the old file/column path for one release; restore from backup if counts differ.
7. **Cut over** — switch reads to DB, then stop writing files, then remove the file path.

## 5. Do NOT migrate — final decision

| Surface | Reason |
|---|---|
| Logs (`telemetry.jsonl`, supervisor/tray/stdout logs, captures) | Operational output, high volume, not agent state; file tooling is better. |
| Tray scripts, service PID/lock/heartbeat, launcher scripts | Bootstrap: must exist before the DB is up. |
| Config, `auth.json`, `store.pass`, `phoenix-link.key`, `.env`, `commands.toml` | Chicken-and-egg + secrets must stay off the DB. |
| Git-shadow checkpoints (`refs/phoenix-checkpoints/…`) | Migrating destroys `git diff`/restore semantics. |
| Caches (`models_dev_api.json`+`.etag`, `.part` downloads, browser profile) | Rebuildable; no value in DB. |
| Compiled-in prompt templates | `include_str!` assets, not mutable data. |
| SurrealKV datastore itself | Already SurrealDB. |

## 5b. Execution status (2026-11-21)

**Completed on the live database:**
- `SURREAL_MEMORY_LIMIT=1 GiB` and `SURREAL_BUCKET_FOLDER_ALLOWLIST=C:/phoenix-bucket` set on the DB process; service launcher updated so this survives restarts.
- `phoenix_local_files` bucket redefined with durable backend `file:/C:/phoenix-bucket` (was `memory`); verified `file::put` → on-disk file → `file::get` round-trip.
- **Brain markdown migrated:** 7 files (`AGENTS`, `BOOT`, `CODE`, `HEARTBEAT`, `MEMORY`, `SECURITY`, `TOOLS`) imported into new `brain_doc` table; byte lengths verified exact against disk.
- **Spill files migrated:** 4 × ~44 KB tool-output files imported into new `tool_spill` table (minor Unicode normalization in a few em dashes; content otherwise intact).
- Code changes committed: `bucket_store::durable_backend()`, MCP `ensure_bucket` switched off `"memory"`, schema no longer defines the non-durable bucket, attachment store writes bytes to the bucket with a `file_ref` pointer and base64 fallback.

**Already in SurrealDB (verified counts):** `skill` 10, `soul_doc` 2, `memory_item` 27, `operator_pref` 9, `prompt_history` 20.

**Not executed (data step, needs staging):** converting the 0 existing base64 attachment rows into bucket pointers (`attachment` table is currently empty, so there is nothing to convert).

**Still on disk intentionally:** config/secrets, logs, tray/service scripts, caches, git-shadow checkpoints. Skills already live in the `skill` table; `skill_doc` is empty and would need an import from `skill` rows (no `SKILL.md` files were found on disk in this install).

Note: the bucket currently has `PERMISSIONS FULL`. Acceptable for a single-user loopback install; add a `PERMISSIONS` clause before exposing the DB to untrusted clients.

## 6. Recommended execution order

1. P0-1 attachments → durable bucket (correctness fix: bucket is currently non-durable).
2. P0-2 skills → `skill_doc` authoritative.
3. Fix `soul_doc` kind mismatch.
4. P1 brain markdown → `brain_doc`.
5. P2 spill/fleets when those subsystems are active.

Verification after each: `EXPLAIN` on new queries, row counts, byte-level blob check, and `/api/health` 200.
