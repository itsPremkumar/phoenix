# Priority Action Plan — Phoenix

Status as of 2026-11-21. This consolidates the remaining important work into an executable order.

## Current state (facts)

- `main` HEAD `93fbb0e`. Kanban work committed: `09744bb`, `b2a561d`, `62d971a`; analysis `93fbb0e`.
- Frontend: `tsc` clean, 15/15 Kanban tests pass, production build served at http://127.0.0.1:8181.
- Backend: `cargo check -p phoenix-kanban` exit 0; 8/8 scope tests pass.
- **Running server is still the installed (older) binary** — backend half of Kanban features is not live.
- **Full CLI build is currently blocked** by another session's in-progress refactor: 12 × `unresolved import phoenix_api_kernel`.
- SurrealDB SDK + server are already 4.0.1. `ORDER BY` audit found no bug; `embedded-db` already opt-in.

---

## P0 — Do first (unblock and make shipped work actually live)

### P0-1. Resolve the `phoenix_api_kernel` refactor blocker
- 12 unresolved imports in `phoenix-api` from the active route-extraction refactor.
- Owner: the other session. Either finish the crate split or revert the imports.
- **Why first:** nothing new can be installed until `cargo build -p phoenix-cli` succeeds.

### P0-2. Rebuild, install, and verify the binary
```
$env:CARGO_TARGET_DIR="C:\phx-t"
cargo build -p phoenix-cli --bin phoenix -j 1
copy C:\phx-t\debug\phoenix.exe C:\Users\PREM KUMAR\AppData\Roaming\phoenix\bin\phoenix.exe
phoenix service stop; phoenix service start
```
- Verifies: `/api/health` 200, project/company counts, a Kanban card's `company_id`/`project_id` round-trip, comment appended to timeline, recurring create/list.

### P0-3. Confirm the live UI
- Open http://127.0.0.1:8181 → Kanban → check Recurring, Export CSV, Company select + cascading Project, bulk scope, Duplicate, comment box.

---

## P1 — High value, needs a decision from the operator

### P1-1. Real semantic embeddings
- Current: `local_embedder = true` uses hashing, not meaning. Vector indexes (18 HNSW + 9 DiskANN, 384-dim) exist but are underused.
- **Decision needed:** OpenAI/Gemini API key, or install local Ollama (free, no key).
- Then: set `embedding_provider`/`embedding_model` in `phoenix.toml`, re-embed existing memory, switch recall to `ORDER BY vector::distance::cosine(...) LIMIT k`.

### P1-2. Typed fields instead of JSON `payload` blobs
- 295 `payload` mentions; e.g. Kanban `CardPayload` stored as one JSON string.
- **Decision:** pilot on `task` table only, using 4.0 `ALTER FIELD ... MIGRATE EXISTING ROWS AS <name> USING <expr> FALLBACK <v>`.
- Benefit: indexable/queryable columns, DB constraints, fewer custom serde bridges.

### P1-3. Company/project back-links
- `task.company_id`/`project_id` are strings, so `MATERIALIZE INTO` can't be used directly.
- **Decision:** convert to `record<...>` links (large migration) or keep strings + reverse queries (no change).
- Benefit of conversion: "all cards for company X" becomes one field read.

---

## P2 — Safety, performance, and completeness

1. **Rebuild indexes for 4.0 layouts** — HNSW with JACCARD/PEARSON, BM25 full-text with deletes; enables SIMD scoring and block-skipping.
2. **Set `SURREAL_MEMORY_LIMIT`** so 4.0 spills large sorts/group-bys to disk instead of failing on this low-RAM machine.
3. **Native file buckets** for the custom attachment store (`phoenix-storage-surrealdb/src/attachment_store`) — 4.0 file storage is stable with presigned URLs.
4. **Client-side transactions** for the capability ledger/outbox writes — keeps ACID with logic in Rust.
5. **Backup/restore drill** — export, import into a fresh namespace, verify counts. Required before any one-way schema migration.

---

## P3 — Deferred / do not do yet

| Item | Why deferred |
|---|---|
| `DEFINE API` migration of `phoenix-api` (118k lines) | Another session is already splitting routes into crates; don't duplicate |
| `BEGIN ISOLATION LEVEL SERIALIZABLE` | SurrealKV refuses it; use snapshot + retries |
| Signed Wasm extensions / Spectron agent memory | Evaluate after core memory works |
| 3.x→4.x data migration | Already on 4.0.1; one-way and risky |
| Remaining world-class plan items (B1 workflow executor, B2 stubs, canonical card store, embeddings, unified event bus) | Separate multi-crate track; B1 currently owned by the other session's refactor |

---

## Decision requests (to proceed past P0)

1. Embeddings provider: **API key** or **local Ollama**?
2. Typed payload pilot: **yes / no** on the `task` table?
3. Company/project: **convert to record links** or **keep strings**?
4. May I touch the other session's `phoenix_api_kernel` refactor to unblock the build, or should we wait for them?
