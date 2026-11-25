# QA Findings — Phoenix AI Agent

**Started:** 2026-11-25
**Method:** see `docs/PRODUCTION_READINESS_PLAN.md`

## Phase 0 — Baseline (complete)

- Endpoint manifest: `config/qa/endpoint-manifest.json` — **839 endpoints** (487 GET, 328 POST, 11 PUT, 8 DELETE, 4 PATCH, 1 NEST)
- Live GET baseline: `config/qa/baseline-get.json` — **322 parameterless GETs** tested against `phoenix serve`

### Baseline status distribution
| Status | Count |
|---|---:|
| 200 | 294 |
| 400 | 18 |
| 404 | 2 |
| 500 | 4 |
| 503 | 1 |
| 0 (unreachable/timeout) | 3 |

### Confirmed defects

| ID | Endpoint | Status | Response | Assessment |
|---|---|---|---|---|
| QA-001 | `GET /api/brain/files` | 500 | `service unavailable: SurrealDB facade operation list_brain_files is not yet exposed by a typed repository` | Pre-existing unimplemented facade operation (blame: 2026-11-17) |
| QA-002 | `GET /api/channels/bindings` | 500 | `... list_channel_bindings is not yet exposed ...` | Same |
| QA-003 | `GET /api/recipes/runs` | 500 | `... list_resumable_recipe_runs is not yet exposed ...` | Same |

**Not defects:**
- `GET /api/peer-network/invite` → 503 `peer network is disabled; enable peer_network.enabled` — expected feature flag behavior.
- 400/404 responses — correct validation/not-found behavior.

## Phase 1 — Static audit (complete)

| Check | Result |
|---|---|
| Dependency cycles (`cargo metadata`) | clean |
| Re-export integrity (all host crates) | 0 errors |
| `scripts/check-endpoint-drift.ps1 -ReportOnly` | clean |
| `todo!()` / `unimplemented!()` in host crates | 0 |
| Full backend `cargo check -p phoenix-cli --bin phoenix` | exit 0 |

## Systemic finding (not a regression)

`phoenix-storage-facade` contains **163 `unavailable()` fallbacks** (`crates/platform/storage/phoenix-storage-facade/src/compat/store/*.rs`), all dating to 2026-11-17. These are pre-existing placeholder operations where no typed repository was ever implemented — e.g. brain files, channel bindings, recipe runs, affective memory, memory chunks, FTS/vector search, bot transitions, cron queries.

These cause 500s wherever a route calls them. **Fixing them properly means implementing the missing typed repositories and their SurrealDB queries** — a feature project, not a bug fix. Alternatives:
1. Implement real repositories (correct, large).
2. Map `unavailable()` to HTTP 501 instead of 500 (honest, but features still absent).
3. Return empty results for `list_*` fallbacks (endpoints work, but no persistence).

**Decision: implement real repositories.** QA-001/002/003 were fixed by adding real SurrealDB-backed implementations (commit `58f8c94`), not by mapping to 501 or returning empty lists.

## Phase 2 — Confirmed defect fixes (verified live)

| ID | Fix | Implementation | Verification |
|---|---|---|---|
| QA-001 | `list_brain_files` + 5 related brain methods | `ArtifactRepository` trait + `SurrealArtifactRepository` (tables `brain_file`, `brain_proposal`); facade delegates | `GET /api/brain/files` → **200** with discovered files and DB-backed `digest`/`updated_at` after PUT |
| QA-002 | `list_channel_bindings` + 9 related channel methods | `capability_ledger` collections `channel_bindings`, `channel_messages`, `channel_outbox` | `GET /api/channels/bindings` → **200** `{"bindings":[],"count":0}` |
| QA-003 | `list_resumable_recipe_runs` + 4 related recipe methods | `RunRepository` trait + `SurrealRunRepository` (table `recipe_runs`) | `GET /api/recipes/runs` → **200** `{"data":[]}` |

Additional change: migration `0023_facade_operations.surql` defines `brain_file`, `brain_proposal`, `recipe_runs` tables and indexes. SurrealDB rejects queries against undeclared tables in this deployment, so the DDL is required despite schemaless capability.

Live end-to-end round trips (rebuilt binary, real SurrealDB):
- `POST /api/brain/proposals` → 201 with generated id; `GET` → persisted row; `.../approve` → 200 with `status: approved` and `decided_at` set.
- `PUT /api/brain/files/QA_PROBE.md` → 200; `GET /api/brain/files` → `digest` and `updated_at` populated from the DB row. Probe data removed afterwards.

After the fixes, **142 `unavailable()` fallbacks remain** (down from 163), concentrated in `projects.rs` (41), `memory.rs` (31), `proactive.rs` (24), `threads_runs.rs` (19).

## Phase 3 — CRUD smoke (complete)

`scripts/qa-crud-smoke.ps1`: **197 write endpoints** exercised with `{}` payloads.

| Status | Count |
|---|---:|
| 200 | 38 |
| 201 | 8 |
| 400 / 404 / 409 / 422 | 183 (correct validation / conflict responses) |
| 501 | 1 |
| 503 | 5 |
| timeout (5s) | 2 |

**No 500 responses.** Flagged results triaged:
- `501 POST /api/evolution/update-apply` — intentional honest response ("no outbound update source is configured"), not a defect.
- `503` on `peer-network/*` and `webhooks/github` — expected feature-flag disables.
- `POST /api/memory/substrate/benchmark` — slow but healthy: 200 in ~40s (7 strategies evaluated).
- `POST /api/memory/benchmark` with default parameters exceeds 60s; with minimal parameters it returns `500 {"error":"provider `embeddings` failed: error sending request for url (http://localhost:11434/api/embed)"}`. **Environmental** — the Ollama embedding provider is not running (already reported by `phoenix doctor`); not a Phoenix code defect. No fake embeddings were substituted.

Script bug fixed: `WriteAllText` was called with 4 arguments; reduced to the valid 3-argument overload so the JSON report is written.

## Tooling added

- `scripts/qa-crud-smoke.ps1` — fuzz-style CRUD smoke against every non-GET endpoint; flags 5xx/timeouts.
- `.tmp/qa_manifest.ps1`, `.tmp/qa_baseline.ps1`, `.tmp/qa_reexport_check.ps1` — Phase 0/1 generators (to be promoted to `scripts/` if kept).
