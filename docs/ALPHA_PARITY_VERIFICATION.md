# Alpha parity: verification record

What was actually executed for the capability-ledger parity work, what it returned, and
what has **not** been run. Nothing in this file is inferred from intent.

Environment: Windows, PowerShell 5.1; `cargo 1.99.1 (5f94df478 2026-08-27)`;
`rustc 1.99.1 (58cf8f9c8 2026-10-13)`. Repositories: `C:\Users\PREM KUMAR\Videos\phoenix`
(Phoenix), `C:\Users\PREM KUMAR\Videos\alpha` (reference).

---

## 1. Route-surface measurement (executed)

Three static tools, no build required:

```powershell
node tools/extract-frontend-endpoints.mjs '<alpha>\frontend\src' alpha-frontend-endpoints.json
node tools/extract-phoenix-routes.mjs '<phoenix>\crates\phoenix-api\src' phoenix-routes.json
node tools/diff-endpoints.mjs alpha-frontend-endpoints.json phoenix-routes.json endpoint-diff.json
```

| Measurement | Result |
|---|---|
| Frontend source files scanned | 295 |
| Distinct API path literals found | 346 |
| After normalization (params, query templates, aliases) | **312** |
| Phoenix route files scanned | 91 |
| Phoenix registered routes | **1007** |
| Frontend paths present in Phoenix | **304** |
| Frontend paths served through an alias | **8** |
| Frontend paths missing | **0** |

Normalization: `{param}`, `:param`, `<param>` and `${...}` all collapse to `{}`;
wildcards collapse to `*`; query strings are dropped.

Before this session's modules were added the same measurement reported **80 missing**
paths; the count reached 0 after `parity/projects.rs`, `parity/harness.rs`,
`parity/scheduled.rs`, `parity/office.rs`, `parity/surfaces.rs` and the apex alias were
registered. The per-path evidence is `docs/ALPHA_FRONTEND_PARITY_MATRIX.md`.

**What this proves:** every path shape the shared frontend calls now resolves to a
registered axum route.
**What it does not prove:** that each handler returns the JSON the UI expects. Method
mismatches (405) and shape mismatches are possible and are listed as open items.

---

## 2. Compilation checks (executed, then stopped)

```powershell
cargo check -p phoenix-storage -p phoenix-storage-surrealdb --message-format short
cargo check -p phoenix-api --message-format short
```

### 2.1 Storage layer - passed

First run failed on one syntax error of mine (`pub use capability_ledger::` missing
braces around the item list). After the fix:

```
Finished `dev` profile [unoptimized] target(s) in 1m 42s
```

No errors from `phoenix-storage` or `phoenix-storage-surrealdb`. The warnings shown were
pre-existing (unused imports in `goal_repository.rs`, `project_repository.rs`,
`recipes.rs`, `routing_repository.rs`, `core.rs`, `graph_repository.rs`,
`swarm_repository.rs`, `task_repository.rs`, `assessment.rs`, and two unused variables in
`phoenix-models/src/schema.rs` and `phoenix-storage/src/goals.rs`).

### 2.2 API layer - passed after three fixes

First run returned three errors:

| Error | Cause | Resolution |
|---|---|---|
| `parity/mod.rs:295 E0252 AppState defined multiple times` | my appended aggregate router re-imported `AppState` | removed the duplicate import |
| `lib.rs:558 E0063 missing field capability_ledger in Extras` | a second explicit `Extras { ... }` initializer | added `capability_ledger: None` |
| `groups.rs:1230 E0599 no method reclaim_group_claim` | **pre-existing**: a handler called a repository method that never existed | composed `release_group_claim` + `claim_group_resource` |

After those fixes:

```
Finished `dev` profile [unoptimized] target(s) in 1m 06s
```

### 2.3 Scope caveat

That successful check covered the storage crates, the ledger wiring, `parity/mod.rs`,
`parity/completion.rs`, and the `groups.rs` repair. It ran **before**
`parity/projects.rs`, `parity/harness.rs`, `parity/scheduled.rs`, `parity/office.rs`,
`parity/surfaces.rs`, the apex alias, the SurrealQL migrations and the ledger test file
were added. The instruction for this session was to write implementation first, so no
further build was run.

**Consequence:** the modules listed above are **uncompiled**. Expect to fix compile
errors before they can be exercised. The most likely spots are axum extractor ordering,
the `RunRow` field used in `cancel_thread_run`, and `serde_json::to_value` on the
channel status type in `channel_connections`.

---

## 3. Tests authored but not run

`crates/phoenix-storage-surrealdb/tests/capability_ledger.rs`:

| Test | Assertion |
|---|---|
| `put_get_and_list_round_trip` | create/read/list round-trip, version starts at 1 |
| `owners_cannot_see_each_others_records` | cross-owner get returns none, list empty, delete false |
| `stale_version_is_rejected` | `version_conflict` on wrong version; correct version advances to 2 |
| `journal_sequence_is_monotonic_per_record` | 1..n per record, independent sequences, `after_seq` filtering |
| `collection_and_id_validation_rejects_unsafe_names` | unsafe collection/id rejected |
| `reversible_migration_drops_and_restores_the_schema` | down removes data, up restores a usable unique-indexed schema |

Command once verification is authorized:

```powershell
cargo test -p phoenix-storage-surrealdb --test capability_ledger
```

No test result is claimed here.

---

## 4. Pre-existing issues observed

1. `crates/phoenix-api/src/routes/groups.rs` called `reclaim_group_claim`, which does not
   exist on `GroupGraphRepository` - the API crate could not compile from a clean tree.
   Repaired by composing the two methods the trait does expose. The repair also fixes the
   semantics: the version found in the tree when this session started released the claim
   and reported `reclaimed: true`, which left the resource unclaimed.
2. `git stash` contains an entry from earlier work
   (`preserve pre-integration staged main edits 2026-10-26`); it was left untouched.
3. `phoenix-coverage-output.json` is an untracked artifact and was left untouched.
4. The repository moved forward underneath this session (HEAD advanced, and the tree
   gained MCP-task work and an apex-on-ledger wiring). No reset, clean or rebase was
   performed; pre-existing changes were preserved.

---

## 5. Open verification work

1. `cargo check -p phoenix-api` on the current tree, then `cargo test -p phoenix-api`.
2. `cargo test -p phoenix-storage-surrealdb --test capability_ledger`.
3. Boot the service with SurrealDB selected and probe each new route: 503 means the
   ledger was not wired into the serve path; 405 means method mismatch; 500 means a
   handler defect.
4. Compare response bodies against the frontend's actual read sites for the six new
   modules - the matrix proves routing, not payload shape.
---

## 6. Full backend surface measurement (executed)

The frontend-only inventory under-counted Alpha: it excluded everything the UI does not
call. This pass measures Alpha's **entire declared route table** (`backend/routes.json`,
958 method/path pairs) with method awareness.

```powershell
node tools/diff-full-surface.mjs '<alpha>\backend\routes.json' '<phoenix>\crates\phoenix-api\src' full-surface-diff.json
node tools/generate-full-surface-doc.mjs full-surface-diff.json docs/ALPHA_FULL_SURFACE_MATRIX.md
```

| Run | Covered | Coverage | Missing |
|---|---|---|---|
| Baseline (this session's start) | 612 / 958 | 63.9% | 346 |
| After peer-network, intelligence, autonomy, missions, evolution, company ops | **717 / 958** | **74.8%** | 241 |

Of the 241 still missing: **116 are method gaps** on paths Phoenix already serves
(e.g. `PATCH /api/groups/{name}`, `DELETE /api/threads/{id}`) and **125 are unserved
paths**. 31 of those 125 are Alpha's `/api/gateway/*` double-mounts of handlers that are
also mounted under `/api/*` — aliases, not capability.

Per-area breakdown and the full backlog: `docs/ALPHA_FULL_SURFACE_MATRIX.md`.

## 7. Static integrity checks (executed, no build)

```powershell
node tools/check-duplicate-routes.mjs '<phoenix>\crates\phoenix-api\src'
```

| Check | Result |
|---|---|
| Duplicate `(method, path)` registrations across 97 route files / 741 paths | **0** (a duplicate would panic at router build) |
| Routes registered vs handlers defined in every `parity/*` module | all defined (7–28 handlers per module) |
| `use super::{...}` imports actually used | none unused |
| Brace balance per module | balanced (59–615 pairs) |

These catch the failure modes that would break the build or the router at startup. They
do **not** prove the code compiles.

## 8. Modules written in this pass — uncompiled

`parity/peer_network.rs` (28), `parity/intelligence.rs` (19), `parity/autonomy.rs` (9),
`parity/missions_ext.rs` (9), `parity/evolution_ext.rs` (10), `parity/company_ops.rs` (23),
plus 11 new routes in `parity/scheduled.rs`. All were written after the last successful
`cargo check`, under the implementation-first instruction. Nothing here was built or run.

Highest compile risks to expect first:

1. `parity/company_ops.rs` — `mutate` closures that both borrow `current` mutably and
   write to captured counters; the `line_advance` handler mutates three arrays at once.
2. `parity/peer_network.rs` — `PeerRepository` method signatures and the assumption that
   its row types are `Serialize` (verified by reading `routes/peers.rs`, not by compiling).
3. `parity/intelligence.rs` — `state.store.list_experts()` requires `ExpertRepository` in
   scope (imported) and the `Store` facade to implement it (it does, in `expert_repository.rs`).
4. `parity/scheduled.rs` — `CronSchedule::parse` argument order and `upcoming_local` return type.
---

## 9. Second implementation pass: +47 covered pairs

After the first pass (74.8%), the next block was implemented the same way: new modules,
no build.

| Module | Routes | Storage |
|---|---|---|
| `parity/arena_ext.rs` | 9 | `arena_run` |
| `parity/mods_ext.rs` | 8 | `mod_registry`, `mod_audit` (+ shared `mod_hold`, `mod_command`) |
| `parity/integrations.rs` | 7 | `integration_lark` |
| `parity/mcp_ext.rs` | 6 | `mcp_server` |
| `parity/channels_ext.rs` | 6 | `channel_runtime`, `channel_action` |
| `parity/agents_ext.rs` | 5 | `agent_definition` |
| `parity/workflows_ext.rs` | 5 | runtime `workflow_plan` / `workflow_run` tables + `workflow_trigger` |
| `parity/harness.rs` (extended) | 7 | shared harness collections |

Measured result: **764 / 958 (79.7%)**, missing 194 (113 method gaps, 81 unserved paths,
of which 31 are `/api/gateway` aliases of existing handlers).

### A duplicate the audit caught

`parity/workflows_ext.rs` initially registered `POST /api/workflows`. The duplicate-route
audit reported it against `routes/workflows.rs:25`, and it was removed: axum panics at
router build when the same method+path is registered twice. The module now uses the
runtime's own `WorkflowRepository` (`insert_workflow_plan`, `insert_workflow_run`,
`get_workflow`, `get_workflow_plan`) instead of a parallel ledger table, so plans and
runs created through the API are the plans and runs the runtime executes.

### Still not built

Everything above is uncompiled. Highest projected compile risks, in order:

1. `parity/workflows_ext.rs` — `WorkflowPlanRow` / `WorkflowRunRow` field construction
   (fields read from `phoenix-storage/src/workflow.rs`, not compiled).
2. `parity/channels_ext.rs` — `manager.health().await` iteration and the `channel` key.
3. `parity/arena_ext.rs` — `mutate_with_state` with a borrowed state name computed from
   the record being replaced.
4. `parity/integrations.rs` — the `mutate_with_state(..., None, ...)` borrow of
   `current["config_session"]`.
---

## 10. Measurement correction (important)

The method-aware diff initially reported **79.7%** coverage. That number was wrong, and
the error was in the measuring tool, not in the routes:

`tools/diff-full-surface.mjs` walked the `.route(...)` expression starting *after* the
path literal, so the opening parenthesis of `.route(` was never counted. Depth returned to
zero at the first handler, which meant a chained `.route(path, get(a).post(b))` was
recorded as `GET` only. Every chained method was therefore invisible — including the ones
this session added.

Fixed by counting from the `.route(` token. Re-measured:

| Run | Covered | Coverage | Pending |
|---|---|---|---|
| First pass (tool bug) | 612 / 958 | 63.9% | 346 |
| Second pass (tool bug) | 764 / 958 | 79.7% | 194 |
| **Corrected measurement** | **870 / 958** | **90.8%** | **88** |

Of the 88: **31 are `/api/gateway/*` double-mount aliases** of handlers that also exist
under `/api/*`, and **7 are method gaps**. The genuine remaining work is **50 unserved
paths** plus those 7 methods — enumerated in `PENDING_ENDPOINTS.md`.

Lesson recorded here because it matters for trust: the earlier "method gap" lists in this
document overstated the gap. The duplicate-route audit was unaffected (it scans method
tokens independently), and it still reports zero duplicates.
---

## 11. Final pass: route table complete

| Run | Covered directly | Coverage | Remaining |
|---|---|---|---|
| First pass | 612 / 958 | 63.9% | 346 |
| Second pass | 764 / 958 | 79.7% | 194 |
| Corrected measurement | 870 / 958 | 90.8% | 88 |
| **After the final pass** | **927 / 958** | **96.8%** | **31 aliases** |

The 31 remaining rows are Alpha's `/api/gateway/*` double mounts. They are answered:

| Family | Count | Mechanism |
|---|---|---|
| `/api/gateway/api/commands/*` | 7 | `lib.rs` `.nest("/api/gateway", routes::commands::router())` - the real handlers |
| `/api/gateway/enterprise/*` | 24 | `parity/gateway_aliases.rs` wildcard `307` redirect to `/api/enterprise/*` |

The diff tool only sees literal `.route("...")` paths, so it cannot credit a nest or a
wildcard. That is a measurement limitation, stated rather than hidden.

Modules added in the final pass: `apex_tail.rs` (3), `goals_ext.rs` (6),
`ops_tail.rs` (18), `tail.rs` (15), `gateway_aliases.rs` (1 wildcard covering 24), plus 3
routes in `parity/projects.rs`, 7 in `parity/surfaces.rs`, 2 in `routes/commands.rs` and
1 alias in `routes/checkpoints.rs`.

### What is *registered* but not fully executing

Route presence is not functional parity. These answer honestly and say what they do not
do; they are the remaining functional gap:

| Surface | Behaviour |
|---|---|
| multimodal OCR/STT/TTS/image/voice | request persisted as `queued`, `executor: "unconfigured"` |
| peer discovery, GitHub publish, remote pairing | request recorded, no network |
| MCP cache reset | reports that no process-local cache exists |
| channel connect/restart/removal | durable config with `applies_on_restart: true` |
| Lark config/auth steps | lifecycle recorded, no client or token exchange |
| evolution update check/apply/skip/recover | intent recorded, no binary swap |
| group merge | request recorded, membership migration not performed |
| supervision recover/adopt | request recorded for the supervisor |
| thread browser navigate | request recorded for the browser driver |
| skills distill / quarantine | decision recorded, tier transition not applied |
| threads regenerate / edit-regenerate prepare | preparation recorded, stream route performs it |
| threadless runs (`/api/runs/stream`, `/wait`) | prepared, points at the thread-scoped run route |
| OAuth start/callback | flow state recorded, no client configured |
| `/api/models/free/catalog`, `/api/side-effects/{id}`, `/api/swarms/{id}/tasks/{id}` | answer only from recorded projections; 503/404 when nothing is recorded |
| `/api/compat/openai/chat/completions` | 503 by design, points at the supported surfaces |
| projects meta-compiler / self-config / RSI / AVO generation | state and history only |

### Verification status (unchanged)

No `cargo build`, `cargo check`, `cargo test` or runtime probe has been run since the
implementation-first instruction. Duplicate-route audit: **0** across 109 files / 813
paths. Everything in this document is routing coverage; behaviour is unverified.