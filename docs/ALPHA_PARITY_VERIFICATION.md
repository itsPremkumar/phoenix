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
node tools/extract-phoenix-routes.mjs '<phoenix>\crates\hosts\phoenix-api\src' phoenix-routes.json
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

`crates/platform/storage/phoenix-storage-surrealdb/tests/capability_ledger.rs`:

| Test | Assertion |
|---|---|
| `put_get_and_list_round_trip` | create/read/list round-trip, version starts at 1 |
| `owners_cannot_see_each_others_records` | cross-owner get returns none, list empty, delete false |
| `stale_version_is_rejected` | `version_conflict` on wrong version; correct version advances to 2 |
| `journal_sequence_is_monotonic_per_record` | 1..n per record, independent sequences, `after_seq` filtering |
| `collection_and_id_validation_rejects_unsafe_names` | unsafe collection/id rejected |
| `reversible_migration_drops_and_restores_the_schema` | down removes data, up restores a usable unique-indexed schema |

`crates/hosts/phoenix-api/tests/alpha_goal_contracts.rs` adds an API-level flow against the
in-memory SurrealDB capability ledger: reject unknown request fields, create/list/detail a
contract, version and approve plans, reject draft and repeated approvals, create an attempt,
advance it through `running` and `succeeded`, and reject illegal transitions. This test is
authored but has not been run.

`crates/hosts/phoenix-api/src/routes/commands.rs` now includes unit cases for lifecycle
command selection, negated verification requests, and phase-hint selection. They are
authored but have not been run. Explicit slash input dispatches through the same command
handler as `/api/commands/execute`; natural-language matches still report the missing
intent-specific handler and execute no work. No runtime result is claimed here.

`crates/hosts/phoenix-api/src/routes/subagent_batches.rs` now validates Alpha's 1–100 batch
list and 1–500 item page limits instead of silently clamping them, and emits the
batch-specific JSONL download filename while rejecting unsafe ID characters in the
header. Manual retries now reset the per-attempt counter, matching Alpha, and retain
the prior run/error as Phoenix audit history. Focused unit cases for these contracts
were authored; they have not been run. The ledger provides transactional
record-plus-event writes and version checks, but the documented native subagent
runtime, automatic lease recovery, and supervised scheduler parity gaps remain.

`crates/hosts/phoenix-api/src/routes/parity/office.rs` now routes configured TTS calls to
`phoenix-tools::audio::synthesize`, returns binary WAV plus Alpha-compatible engine/tier
headers, validates the request and voice ID, and reports TTS configuration in the frontend's
capability matrix without probing provider reachability. Unconfigured providers return a
structured 503, and provider failures include one redacted attempt record. Validation unit
cases were authored but not run. No build or endpoint request was performed.

The same routes now handle Alpha's multipart `audio` STT upload through the bounded shared
audio client when `tools.stt` and a valid HTTP(S) `tools.stt_endpoint` are configured. It
accepts Alpha's WAV/MP3/M4A/OGG/FLAC/OPUS/WEBM suffix set, bounds the request and file sizes,
and returns `{ok,text,language,engine,tier,attempts,note}` for the frontend. Unconfigured or
failed providers return a structured 503. Alpha's local Whisper fallback chain is still not
ported. OCR now accepts Alpha's multipart `image` field with its supported image suffixes and
calls the existing Phoenix vision client using `tools.vision=true` and `tools.vision_model`
(or the configured default model); it
returns the Alpha OCR result shape or a structured 503 without fabricating text. Phoenix's
vision client imposes an 8 MiB image limit, lower than Alpha's 15 MiB endpoint limit. Endpoint,
suffix, and media-type validation cases were authored but not run; no build or endpoint request
was performed for these changes. Image generation now validates the Alpha JSON request, uses
the configured Phoenix image-generation model, and returns Alpha's `b64` or `url` shape; it
returns a structured 503 if generation is disabled, fails, or returns no usable image. Prompt
size and dimensions are validated. Unit cases for dimension validation were authored but not run.
Each multimodal provider call now creates an owner-scoped `running` capability-ledger record
and journal event before making the outbound call, then records `succeeded` or `failed` with a
second event. The new `GET /api/multimodal/requests`, `GET /api/multimodal/requests/{id}`,
and `GET /api/multimodal/requests/{id}/events` routes read that history through the same
SurrealDB ledger and enforce `runs:read`. They store
media sizes, text/prompt lengths, and result metadata rather than media bytes, transcripts,
image payloads, or raw provider errors. No schema migration is needed beyond the existing
reversible capability-ledger migration. A storage integration case for lifecycle events and
owner isolation was authored but not run. A process interruption after the `running` record
can leave it in that state; automatic stale-execution recovery is not implemented.

Command once verification is authorized:

```powershell
cargo test -p phoenix-storage-surrealdb --test capability_ledger
```

No test result is claimed here.

## Source-only work since the recorded checks

Subsequent code-first edits add the durable MCP task lifecycle, SurrealDB task
repository and migrations, owner-scoped API routes, worker startup wiring, atomic
terminal inbox notices, and thread-bound Agent notification dispatch with observation,
bounded retries, capacity deferral and dead-lettering. An observation deferral now keeps
the run ID so the worker resumes observing the same Agent run. Source-level integration
cases cover terminal transitions, cancellation, dispatch-state persistence, and already-
terminal task inserts. The run-start path now has a configured process-wide admission
limit (`server.max_in_flight_runs`), reports a distinct retryable capacity diagnostic, and
lets MCP notification delivery persist capped exponential capacity waits without spending
the notification failure budget. A pure backoff unit case and a SurrealDB capacity-wait
integration case were added. The APEX dispatch recovery changes and additional route
parity work are also newer than the checks above.

Run admission was extended to direct `execute_turn` callers, closing the prior gap for
channels, commands, recipes, and automations. The GitHub webhook now derives stable thread
and run IDs from `X-GitHub-Delivery`, persists through the configured conversation/run
lifecycle, and returns a retryable 429 before acknowledging when capacity is exhausted.
Source coverage now includes duplicate-delivery behavior. These changes remain source-only
and unverified; the status above must not be read as runtime confirmation.

These edits have **not** been compiled or executed. The preceding check results do not
cover them and must not be used as evidence that these additions build or work at runtime.
The next verification pass must compile the touched workspace crates, apply the SurrealDB
migrations against a disposable database, run the focused repository/API tests, then
verify frontend calls against the live Phoenix server.

---

## 4. Pre-existing issues observed

1. `crates/hosts/phoenix-api/src/routes/groups.rs` called `reclaim_group_claim`, which does not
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
node tools/diff-full-surface.mjs '<alpha>\backend\routes.json' '<phoenix>\crates\hosts\phoenix-api\src' full-surface-diff.json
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
node tools/check-duplicate-routes.mjs '<phoenix>\crates\hosts\phoenix-api\src'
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
| multimodal voice | request persisted as `queued`, `executor: "unconfigured"`; STT and TTS use configured OpenAI-compatible endpoints, OCR uses the configured Phoenix vision model, and image generation uses the configured Phoenix image model. Alpha's local engine fallback chains are not ported |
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
---

## 12. Build and runtime verification (executed)

The instruction changed: the backend was compiled and run.

### 12.1 Build

```powershell
cargo check -p phoenix-api                     # passed after the fixes below
cargo build -p phoenix-cli --bin phoenix       # Finished dev profile in 8m 40s (cold)
```

`doctor` reports the engine as `surrealkv://phoenix.surrealdb`, namespace/database
`phoenix/phoenix`, server `127.0.0.1:8181`, authentication disabled (local operator mode).

### 12.2 Pre-existing compile failures that had to be repaired

The tree did **not** compile at HEAD. Each of these blocked the build and was fixed
minimally, without changing behaviour:

| Site | Error | Repair |
|---|---|---|
| `phoenix-storage/src/mcp_task_repository.rs` | `impl Store` with no `Store` in scope (13 errors) | `impl crate::Store` |
| `phoenix-mcp/src/tasks.rs` | `pub mod service;` with no file and no references | declaration commented out with a note |
| `phoenix-storage-surrealdb/src/runtime.rs` | `SurrealRepositories` initializer missing `mcp_tasks` | field added to `scoped_to` |
| `phoenix-tools/src/lib.rs` (3 sites) | `context` moved then reused | clone at the move sites |
| `phoenix-api/src/routes/apex.rs` | `BTreeSet` not imported | import added |
| `phoenix-api/src/routes/enterprise_pipeline.rs` (2) | borrow of `failed_body` held across a move | status read into an owned `String` first |
| `phoenix-api/src/routes/parity/completion.rs` | `Option<&String>::as_deref()` yields `&String` | `status.map(String::as_str)` |
| `phoenix-api/src/routes/subagent_batches.rs` (2) | `ThreadId::as_str` does not exist | `is_some_and(\|v\| v == thread_id.to_string())` |
| `phoenix-api/src/routes/mcp_tasks.rs` | moved `row.error` out of a shared reference | `as_ref().map(...)` |

### 12.3 Defects found only by running it

1. **Duplicate routes (6).** axum panics at router build on an overlapping method route.
   Four were mine (`GET /api/harness/runs`, `POST /api/workflows/{id}/plans`,
   `POST/DELETE /api/workflows/triggers`, `POST /api/capability-mesh/{compose,route,team}`,
   `POST /api/threads/{id}/runs/{id}/cancel`), two were pre-existing overlapping path
   pairs that are legal because their methods are disjoint. My static checker missed the
   aliased handlers (`post_route(...)`), so it now accepts method-name suffixes too.
2. **Table collision.** `capability_record` already belonged to the capability mesh
   (`bot_name`, `capability`, `status`, `score`, `samples`). Every ledger insert failed
   with `Couldn't coerce value for field 'bot_name': Expected string but found NONE`.
   The ledger tables are now `capability_doc` and `capability_doc_event` - schema,
   adapter and migrations renamed; the mesh tables were not touched.
3. **Silent journal failure.** `math::max(seq)` returns SurrealDB's `number` union, which
   decodes to neither `i64` nor `f64` (`Expected int/float, got number`), and casting
   `-Infinity` (the empty-set result of `GROUP ALL`) to `int` fails. Every journal write
   was therefore dropped, and callers using `let _ = journal(...)` never noticed. The
   query is now `SELECT VALUE seq ... ORDER BY seq DESC LIMIT 1`.
4. **The ledger was never wired into the serve path.** Every capability route answered
   `503` with `{"stable":false,...}` because `Extras::capability_ledger` was `None`.
   `SurrealRepositories` now carries `capability_ledger`, and `serve.rs` passes it into
   `Extras`.

### 12.4 Runtime results (server on 127.0.0.1:8181)

Verified end-to-end against the running binary, with real writes to SurrealDB:

| Surface | Evidence |
|---|---|
| Probes | `GET /health` 200, `GET /health/ready` 200, `GET /api/health` 200 |
| Ledger health | `GET /api/completion/health` → `{"backend":"surrealdb","durable":true}` |
| Completion lifecycle | create 201 → contract 200 → **start 200** → task 201 → verify 200 → finalize 200 (`complete:true`), journal shows 3 events; a finalize before verification returns 200 with `blockers:[tasks_unverified]` |
| Project autonomy | perpetual start/heartbeat/discover/consolidate/status/**stop** 200; `rsi/cycle` 200 → `rsi/status` 200 (`best_metric:0.42`); meta-compiler compile 200 → lineage 200 |
| Harness | bundle create 201, status counts the bundle |
| Arena | run create 201, pairings 200 (2 for 2 rounds), card 200, winner 200 (`"winner":"p1"`), estimate 200 |
| Company | bootstrap 201 then 409 (idempotent), kanban card 201, status 200 with `by_column` |
| Missions / peers / sentinel | mission 201 + list 200; conversation 201 + transcripts 200; sentinel run 201, analytics 200 |
| Intelligence | state 200 (24 collections), health 200, journal 200, difficulty 200 (`hard`, ratio 0.375) |
| Guards | `POST /api/commands/phase-transition` 201 for a legal transition, **409** for an illegal one; contract without `goal_id` 400; contract for a nonexistent goal **404** `goal ... not found` (referential integrity) |
| Aliases | `GET /api/gateway/api/commands` 200 (real handlers); `GET /api/gateway/enterprise/hierarchy` **307** to `/api/enterprise/hierarchy` |
| Fail-closed | `GET /api/models/free/catalog` 503, `POST /api/compat/openai/chat/completions` 503 (by design) |

### 12.5 Still unverified

* The happy path of a goal contract could not be exercised: the contract repository
  requires an existing goal, and no goal-creation path was driven in this run. Creation
  against a missing goal is verified (404).
* Streaming surfaces (`/api/threads/{id}/runs/stream`, SSE) were not exercised.
* The frontend was not run against this server; payload shapes are verified by hand only
  for the endpoints in the table above.
* At the time of the recorded runtime pass, multimodal operations only queued intent. The
  current source now executes configured TTS/STT/OCR/image-generation providers and journals
  their lifecycle in SurrealDB, but those changes have not been compiled or runtime-verified.
  Channel connect, OAuth, update lifecycle, browser navigate, and skills distill still record
  intent without performing their external operation.
### 12.6 Ledger contract tests (executed)

```powershell
cargo test -p phoenix-storage-surrealdb --test capability_ledger
```

```
running 6 tests
test put_get_and_list_round_trip ... ok
test reversible_migration_drops_and_restores_the_schema ... ok
test stale_version_is_rejected ... ok
test collection_and_id_validation_rejects_unsafe_names ... ok
test journal_sequence_is_monotonic_per_record ... ok
test owners_cannot_see_each_others_records ... ok
test result: ok. 6 passed; 0 failed; 0 ignored
```

One test needed correction, and it is worth recording why: it asserted that a read
after the down migration returns `None`. After `REMOVE TABLE` SurrealDB *errors* on a
read of the missing table, so the assertion was wrong, not the code. It now asserts the
stronger property - the record is never returned - which holds for both outcomes.

## 13. Supervision source pass (not yet verified)

`crates/hosts/phoenix-api/src/routes/supervision.rs` now accepts authenticated worker heartbeats,
persists owner-scoped worker snapshots through the SurrealDB capability ledger, detects frozen
progress across three consecutive beats, and evaluates
leases in fleet/anomaly reads. The frontend's flat fleet map and reserved observation keys
are retained. `/observation`, `/anomalies`, `/recover`, and `/adopt` are also mounted; recovery
requests are durable but explicitly report that no process restart, hot replacement, task
handoff, or parent-child orphan adoption occurred. Worker identity keys are SHA-256-derived;
only a bounded heartbeat window and bounded anomaly/recovery history are retained per worker.
Routine beats update the worker snapshot without an append-only journal event; registration,
new anomaly detection and recovery transitions emit events.
Pure validation, freeze-detection, and lease-status test cases were authored but not run.
No new schema migration was needed because these records use the existing reversible,
owner-scoped capability-ledger tables. This source has not been compiled or runtime-tested.

## 14. Post-check source changes (not yet verified)

The supervision source was tightened so frozen-progress detection does not span task
changes, a returning heartbeat resolves stale lease incidents, and a recovery request alone
does not resolve an anomaly.

`crates/hosts/phoenix-api/src/routes/apex.rs` now fences a `starting` dispatch that has no
durable run after 60 seconds. Its dispatch is marked failed with `run_status: unknown`,
`recovery_required: true`, and `automatic_retry: false`, atomically with its audit event
in the SurrealDB ledger. The session remains active with a failed dispatch projection so
the existing administrator replan route can be used; that route now accepts this case only
after the administrator acknowledges possible external side effects, records the unknown
outcome in dispatch history, and clears the recovery-required flag. This prevents automatic
duplicate dispatch but cannot establish whether an external effect occurred. A deterministic
stale-claim boundary unit test was added but not run. These changes have not been compiled,
tested, or runtime-probed.

The shared Bot Ops handoff request was compared with Alpha's `TaskHandoffRequest` and
`execute_handoff` implementation. Phoenix now accepts the frontend fields (`task_id`,
`from_bot`, `to_bot`, `objective`, optional context/artifact/criteria/notes), validates
sender and recipient profiles and the recipient's dispatchable state, and persists the
Alpha-shaped accepted package plus its journal event through the owner-scoped capability
ledger. Administrator authorization is enforced when authentication is configured. This
is source-only; neither the API test path nor SurrealDB transaction behavior has been run.

The shared work-discovery matcher was also compared with Alpha's scoring function. Phoenix
now validates the Alpha task/skill/department/limit inputs, ranks active and sleeping bots
with the same bounded department/keyword/skill/reputation weights, reports stable reason
strings, and returns `matches` plus the prior Phoenix `data` alias. The lookup now uses the
configured bot repository and propagates storage failures instead of treating them as an
empty roster. A SurrealDB-backed endpoint test source covers ranking, archived-profile
exclusion, response compatibility, and invalid limits; it has not been executed.

---

## 13. Round 3 runtime results and the current build blocker

### 13.1 Newly verified against the running server (before the tree moved)

These were executed against the binary built in §12 and answered correctly:

| Surface | Evidence |
|---|---|
| Harness runs | bundle 201 → run 201 (`hrun_…`) → events 200 (1 event) → cancel 200 → resume 200; bundle detail 200; bundle diff 200 (`added:[{key:"x"}]`) |
| Harness maintenance | experiences 200, `experiences/maintain` 200 (`retention_days:30`), budgets 200 (`configured:false` with a reason) |
| Peer messaging | conversation 201 → message 201 → `messages/{id}/read` 200 → conversation 200 → transcript search 200 (1 hit) → analytics 200 (`by_direction:{outbound:1}`) → export 200 |
| Agents | create 201 → get 200 → update 200 → `agents/check` 200 (`ok:true`) → delete 200 |
| MCP | server create 201, config list 200, cache reset 201 (`cleared:false`, state-only) |
| Mods | hold create 201 → approve 200 → approve again **409**; chain 200 |
| Missions | create 201 → acceptance 200 → `planned→active` 200 → `active→completed` **409** (acceptance criteria unmet) → events 200 (3) |
| Evolution | candidate 201 → gate before benchmark **409** → benchmark 200 → gate pass 200 → rollback 200; identity 200; update-check 201 (`available:null`, state-only); update-state 200 |
| Scheduled tasks | create 201 → get 200 → pause 200 → resume 200 → **trigger 200** (occurrence claimed) → runs 200 (1 run) → deliveries 200 → delete 200; `preview-cron` 200 (3 upcoming instants) |
| Supervision / jobs / arena | heartbeat 201 + observation 200; job create 201 → detail 200 → logs 200 → cancel 200; arena run 201 → stop 200 → delete 200 |

### 13.2 Defect found and fixed in round 3

**MCP servers were keyed inconsistently.** `POST /api/mcp/config/servers` stored a
generated id (`mcp_<uuid>`), while `PUT /api/mcp/config/server` and
`DELETE /api/mcp/config/servers/{name}` address a server **by name** - so both returned
404 for a server the create route had just made. The create route now uses the name as
the record id (and refuses a duplicate name), which is what the other two routes assume.

### 13.3 Goal contracts: verified guard, blocked happy path

`POST /api/goals/contracts` with a nonexistent goal returns **404**
`goal `...` not found`, i.e. the contract repository enforces referential integrity.

The happy path could not be exercised: goals are created only by the autopilot, and
`POST /api/autopilot/goals` answers **503** - `the autopilot is not running; set
[autonomy] enabled = true and restart`. This installation has autonomy disabled. That is
a configuration choice, not a defect, and it was left unchanged.

**Consequence to record:** goal-contract creation is unreachable on a deployment with
autonomy disabled. Either the autopilot must run, or goals need a creation path that does
not depend on it.

### 13.4 Current build blocker (external, not from this work)

A second writer is editing the same modules right now (`parity/projects.rs`,
`parity/goals_ext.rs`, `parity/surfaces.rs`, plus `subagent_batches.rs`,
`phoenix_trust::Origin`, `phoenix-api/Cargo.toml` and `war_room_repository.rs`). File
mtimes advanced while this session was building, and the tree does not compile at
`8adf767`:

| Error | Site |
|---|---|
| 6 × `cannot borrow … as mutable because it is also borrowed as immutable` | `parity/projects.rs` (counters captured by `mutate_and_journal`'s two closures) |
| ``match`` arms have incompatible types: expected `Response`, found `PhoenixError` | `parity/goals_ext.rs:529` |
| `no field body on type &mut Value` | `parity/goals_ext.rs` (code written against a different helper contract) |
| `no variant Api for phoenix_trust::Origin` (2) | `parity/surfaces.rs:1407,1440` |
| `borrow of moved value: id` | `routes/subagent_batches.rs:1148` |

Repairs made during this session that unblocked earlier builds (mcp-task repository path,
dangling `mod service`, missing `mcp_tasks` field, moved `context` in `phoenix-tools`,
`BTreeSet` import, `failed_body` borrows, `phoenix-mcp`/`async-trait` dependencies,
`Store` typing in `war_room_repository`) are already in the tree; the errors above arrived
**after** them.

Until one writer owns these files, a green build cannot be held long enough to finish
runtime verification.
---

## 14. Round 3 completed: build green, surfaces verified

`cargo build -p phoenix-cli --bin phoenix` → **Finished dev profile in 6m 07s**, and the
server was restarted on `127.0.0.1:8181` (SurrealKV engine).

### 14.1 Repairs needed to get there

The tree was red at `8adf767` from concurrent edits. Every one of these was fixed in
place, and the build now holds:

| File | Problem | Repair |
|---|---|---|
| `parity/mod.rs` | journal payload closure moved; `FnOnce` cannot be called on a retry | `FnMut(&Value) -> Value`, computed before the body is moved into the write |
| `parity/projects.rs` (7 sites) | six `cannot borrow as mutable` conflicts between the apply closure and the journal payload | counters moved to `Mutex` (not `Cell`: `Cell` is `!Sync`, which made the handler futures `!Send` and axum rejected them as handlers) |
| `parity/projects.rs` | `items.contains(&task_id)` on `Option<&mut Value>` | explicit `is_some_and` over the array |
| `parity/goals_ext.rs` | `Err(response) => response` mixing `Response` and `PhoenixError`; `current.body` on a `&mut Value` | `map_error(error)`; field access on the value itself |
| `parity/surfaces.rs` (2) | `phoenix_trust::Origin::Api` does not exist | `Origin::Product` |
| `parity/surfaces.rs` | MCP servers created with a generated id but addressed by name | create now keys by name and refuses duplicates |
| `routes/browser.rs` | let-chain (`if let … = x && cond`) requires Rust 2024 | nested `if let` |
| `routes/webhooks.rs` | `let started = match … }` missing its semicolon | `};` |
| `routes/subagent_batches.rs` | `id` moved then borrowed | `id.clone()` |
| `phoenix-api/Cargo.toml` | `phoenix-mcp` and `async-trait` had been dropped from `[dependencies]` | restored |
| `war_room_repository.rs` | transaction closure returned `PhoenixError`, engine requires `SurrealError` | inner `Result` + boundary map |
| `phoenix-storage` / `phoenix-mcp` / `phoenix-tools` | earlier blockers (§12.2) | unchanged fixes |

### 14.2 Verified against the running binary (round 3, final)

All of these answered 2xx with real payloads:

| Group | Endpoints |
|---|---|
| Harness | bundle create 201 · run create 201 · run events 200 · cancel 200 · resume 200 · bundle detail 200 · bundle diff 200 · experiences 200 · maintain 200 · budgets 200 |
| Peers | conversation 201 · message 201 · message read 200 · conversation 200 · transcript search 200 · analytics 200 · export 200 · **trust PATCH 200** |
| Agents | create 201 · get 200 · update 200 · check 200 · delete 200 |
| MCP | server create 201 · **update 200** · config 200 · **delete 200** · cache reset 201 |
| Mods | hold create 201 · approve 200 · approve again 409 · chain 200 |
| Missions | create 201 · acceptance 200 · `planned→active` 200 · `active→completed` 409 (criteria unmet) · events 200 |
| Evolution | candidate 201 · gate-before-benchmark 409 · benchmark 200 · gate 200 · rollback 200 · identity 200 · update-check 201 · update-state 200 |
| Scheduled | create 201 · get 200 · pause 200 · resume 200 · trigger 200 · runs 200 · deliveries 200 · delete 200 · preview-cron 200 |
| Ops | supervision heartbeat 201 · observation 200 · arena run 201 · stop 200 · delete 200 |

### 14.3 Two findings that are behaviour, not bugs

1. **`POST /api/jobs` now returns 401.** The job surface was extended by concurrent work
   into a real command executor: it requires an authorized principal (`Action::Create`)
   *and* a `command`. With authentication disabled, every caller is the anonymous
   principal, which holds no permissions - so background jobs cannot be created on a
   no-auth local server. That is a defensible security posture (a server anyone can reach
   must not run arbitrary commands), but it makes the surface unusable locally unless
   auth is enabled. Recorded, not changed.
2. **`POST /api/autopilot/goals` still returns 503** (`[autonomy] enabled = false`), which
   keeps the goal-contract happy path unreachable (§13.3).

### 14.4 Data left behind by the pre-fix MCP bug

The earlier build created MCP servers under generated ids (`mcp_<uuid>`). Those records
survive, so `GET /api/mcp/config` lists them alongside name-keyed servers. They are inert
(the update/delete routes cannot address them). Cleaning them needs a one-off
`DELETE FROM mcp_server WHERE record_id LIKE 'mcp_%'` against the datastore, which was not
run because it is destructive.
---

## 15. Tray icon, automatic start, and the stale-lock defect

### 15.1 What was added

| Piece | Location |
|---|---|
| `phoenix tray [--install|--uninstall|--status|--open|--quiet]` | `crates/hosts/phoenix-cli/src/tray.rs`, `cli.rs`, `main.rs` |
| Notification-area host (WinForms `NotifyIcon`, live health, menu, drawn icon) | `crates/hosts/phoenix-cli/assets/tray.ps1` (embedded via `include_str!`) |
| Autostart registration | `HKCU\...\Run\PhoenixTray` = `"<exe>" tray` |
| Agent autostart | Task Scheduler task `com.phoenix.agent` (ONLOGON) |

Documentation: `docs/WINDOWS_TRAY_AND_AUTOSTART.md`.

### 15.2 Verified state

```
phoenix tray --status
startup:  registered
icon:     running
server:   healthy (200)
ui:       http://127.0.0.1:8181
```

* `schtasks /Query /TN com.phoenix.agent` → `Last Result: 267009` (0x41301, "task is
  currently running") after `schtasks /Run`.
* `GET /api/health` → `{"status":"ok","version":"0.1.0"}` with the agent started by the
  task, not by this session.
* Registry value present; tray host process alive and matched by `.phoenix/tray/tray.pid`.

**Not verified:** the icon's visual presence in the notification area (needs a human at
the screen) and behaviour across a real sign-out/sign-in.

### 15.3 Defects found and fixed while building this

1. **Stale supervisor lock blocked startup permanently.** `InstanceLock::acquire` treated
   an existing lock file as proof of a running supervisor. A forced kill or a crash leaves
   the file behind, so `phoenix service run` refused to start forever with
   `the supervisor <pid> is already running (lock: ...)` - which is exactly what blocked
   the scheduled task (exit code 1). The lock is now reclaimed when the recorded pid is
   not alive (`crates/hosts/phoenix-supervisor/src/state.rs`).
2. **Task Scheduler had no working directory.** The registered action ran in
   `C:\Windows\System32`, where Phoenix cannot find `.phoenix` (config, datastore, logs).
   Registration now pins the working directory and the config path, and the installed task
   carries an explicit `WorkingDirectory` plus `ExecutionTimeLimit=PT0S`.
3. **The tray's health probe reported a healthy server as "no response".** Two causes:
   reading the whole response waited for a close a kept-alive connection never sends, and
   a 1.5 s budget was too short for this server's cold first answer (measured 7.9 s on the
   first `/api/health`, ~1 s afterwards). The probe now reads only the status line with a
   10 s budget; the icon polls every 10 s.
4. **A stale tray host kept the single-instance mutex**, so a newly launched tray exited
   silently and `--status` reported "not running". Recovered by terminating the old host;
   `--status` now matches the pid file against a live process.
5. **`PhoenixError::Conflict` was used in `bot_repository.rs` but does not exist**; mapped
   to `PhoenixError::Invalid` (a client-visible state conflict).

### 15.4 Operational note

The server's first request after a cold start measured **7.9 s**; steady state is about
**1 s** for `/api/health`. That is slow for a health probe and is recorded here as a
performance finding, not something this change altered.
---

## 16. Latency corrected, multimodal promoted, and six more concurrent-edit fixes

### 16.1 The latency finding was my measurement error, not the server

§15.4 recorded "first request 7.9 s, steady state ~1 s". Re-measured with `curl`
(which has no runtime startup cost):

| Endpoint | Samples | Latency |
|---|---|---|
| `/api/health` | 5 sequential | 22, 11, 10, 11, 13 ms |
| `/health` | 1 | 15 ms |
| `/api/ready` | 1 | 11 ms |
| `/api/completion/health` | 1 | 11 ms |
| `/api/intelligence/health` | 1 | 10 ms |

The 1 s and 7.9 s numbers came from `Invoke-WebRequest`, whose first call in a fresh
PowerShell pays .NET/JIT startup, plus a genuinely cold server. **Withdrawn**: the server
is not slow, and no performance work is needed on this evidence.

### 16.2 Multimodal is no longer "queued only"

The capability surface now reports a real matrix instead of a static statement:

* `GET /api/multimodal/capabilities` returns, per modality, `status`,
  `engine` (`phoenix_vision_model`, `phoenix_openai_compatible`), `executor`, `tier` and
  the exact configuration that would enable it - for example
  *"enable tools.vision and configure tools.vision_model to enable image text extraction"* -
  with the note that it reports configuration without an outbound probe.
* The endpoints take **multipart/form-data**: `POST /api/multimodal/ocr` with a missing
  field answers `422 {"detail":"multipart field 'image' is required"}`.
* With a real PNG and no vision model configured:
  `503 {"detail":{"capability":"ocr","error":"multimodal_unavailable","message":"enable tools.vision and configure tools.vision_model ...","attempts":[]}}`.
  Nothing is fabricated, and no queue record is created for a request that never ran.
* History exists: `GET /api/multimodal/requests` → `{"count":0,"requests":[]}` (and
  `/{id}`, `/{id}/events`).

### 16.3 Six compile breakages cleared to reach this state

All from concurrent edits; each fixed in place:

| Site | Problem | Repair |
|---|---|---|
| `phoenix-agent/src/lib.rs` | `if call.name == "skill" && let Some(..)` - let-chains need Rust 2024, workspace is 2021 | cloned allowlist + `if let` |
| `phoenix-orchestrator/src/lib.rs` | `TaskIdentity` initializer missing 6 new fields | added with `None` ("inherit") |
| `parity/mod.rs` | `unavailable(&str)` called with `String` | `impl AsRef<str>` |
| `parity/agents_ext.rs`, `browser_stream.rs`, `peer_network.rs` | `serde_json::from_str` with an uninferable type | `from_str::<Value>` |
| `parity/agents_ext.rs` | `and_then` returned a reference into a temporary `Value` | `.as_ref()` before the chain |
| `routes/subagent_batches.rs` | `state` moved into a worker then borrowed in a later closure | `state.clone()` |

Related earlier fixes in this area: `PhoenixError::Conflict` did not exist
(`bot_repository.rs`), and `war_room_repository.rs` returned `PhoenixError` from a
transaction that requires `SurrealError`.

### 16.4 Tray and autostart still green after the rebuild

```
startup:  registered
icon:     running
server:   healthy (200)
```
---

## 17. Two "recorded but not applied" surfaces are now applied

### 17.1 Skill quarantine moves the tier

`POST /api/skills/tiers/quarantine` used to write a decision record with
`tier_change: "not_applied"`. It now calls
`SkillRepository::set_skill_tier(.., SkillTier::Quarantined, ..)` - the same transition
`POST /api/skills/tiers/{name}/graduate` uses - and only then records the decision.

Verified round trip against the running server:

```
POST /api/skills/tiers/quarantine {"skill":"coding","reason":"..."}
→ 201 {"tier_change":"applied", "state":"quarantined", "id":"coding"}

GET /api/skills/tiers/quarantine
→ {"data":[{"skill_name":"coding","tier":"quarantined","reason":"...","promoted_at":"...Z"}]}

POST /api/skills/tiers/coding/graduate
→ 200 {"skill_name":"coding","tier":"graduated"}

GET /api/skills/tiers/quarantine
→ {"data":[]}
```

The listing is served from the skill repository, so it proves the tier moved rather than
that a note was written.

### 17.2 Group merge migrates membership

`POST /api/groups/{name}/merge {"into": "..."}` used to record an intent with
`state_only: true`. It now resolves both groups in the group repository, copies every
**active** source member the target does not already hold (preserving the member's role),
and records the result. The source group is deliberately left in place: deleting a group
and its transcript is a destructive act a merge must not perform implicitly.

Verified:

```
POST /api/groups/merge-src/members {"bot_name":"bot-alpha","role":"reviewer"} → 201
POST /api/groups/merge-src/merge {"into":"merge-dst"}
→ 201 {"moved":["bot-alpha"], "already_present":[], "source_group":"unchanged", "state":"applied"}
GET  /api/groups/merge-dst/members
→ {"data":[{"bot_name":"bot-alpha","role":"reviewer","state":"active"}]}
```

Role preservation is the part that matters: a merge that dropped roles would silently
demote every reviewer it moved.

Note: the two verification groups (`merge-src`, `merge-dst`) are left in the local
datastore; deleting them was not performed because it is destructive.

### 17.3 Remaining state-only surfaces after this

OAuth token exchange, the update-apply pipeline, and browser navigation. Each needs an
external client (an OAuth app, an artifact source, a browser driver) that this build does
not have; they record the request and say so.
---

## 18. A real schema-rollout defect, found by a test that failed for the right reason

`capability_ledger` grew from 6 tests to 11 (thread-scoped listing, monotonic journal,
owner isolation, migration reversibility, ...). Ten passed and one failed:

```
---- reversible_migration_drops_and_restores_the_schema ----
create after up: Storage("... Found field 'thread_id', but no such field exists
for table 'capability_doc' ...")
```

This was **not** a flaky test and **not** a stale assertion to relax. The write path
persists `thread_id` on every record, but the test re-applied only
`0072_capability_ledger.up.surql` after the down migration, and `thread_id` is defined by
`0076_capability_thread_query.up.surql`. A datastore built that way is broken for writes.

The shipped migrations were already correct and layered:

| Migration | Contribution |
|---|---|
| `0072_capability_ledger` | tables `capability_doc`, `capability_doc_event`, owner/state indexes |
| `0076_capability_thread_query` | `thread_id` field, backfill from `body_json`, thread index |
| `0077_capability_recovery_index` | cross-owner recovery scan index |

The defect was in the **test's rollout path**, so the repair was to replay the upgrade
sequence a fresh install actually performs - `0072` then `0076` then `0077` - instead of a
single first step. Nothing was weakened; the assertion that `Some(0)` refuses an existing
record still runs, and the unique index is still proven to guard duplicates.

```
cargo test -p phoenix-storage-surrealdb --test capability_ledger
test result: ok. 11 passed; 0 failed; 0 ignored
```

The lesson worth keeping: an "idempotent, reversible migration" claim is only true of the
whole sequence. Verifying step one in isolation proves nothing about a fresh install.
---

## 19. Five failing tests were five real defects, not flakes

`cargo test -p phoenix-api --lib` at the start of this round: **99 passed, 5 failed**.
Every one of the five was a genuine bug. Final state: **104 passed, 0 failed**.

### 19.1 A route that panicked on a missing key (`subagent_batches`)

```rust
object["result_truncated"] = json!(...);   // Map's IndexMut panics when absent
```

`serde_json::Map`'s `IndexMut` is strict, so any batch item that had a `result` but no
`result_truncated` panicked with `no entry found for key` - a 500 on a public route, not
just a test failure. Replaced with `insert`, which creates the key.

### 19.2 A test that could not be satisfied (`sessions`)

```rust
let decision = "maybe".trim().to_ascii_lowercase();
assert!(matches!(decision.as_str(), "accept" | "approve" | "deliver"));
assert!(matches!(decision.as_str(), "refuse" | "reject" | "deny"));
```

Both assertions on the same value are contradictory: `"maybe"` cannot be in both lists.
The comment claimed the wording was "testable without a store", but the matching was
inline in an async handler. The decision table is now a pure `parse_decision()` with a
real test covering accept words, refuse words, case/whitespace, and near-misses
(`acceptt`, `delivered`).

### 19.3 Stale version reported as 403, not 409 (`bots`)

`create_bot_profile_proposal` returned `PhoenixError::PermissionDenied` when
`base_version` did not match. A client that lost a race was told it lacked permission,
which is both wrong and unactionable. Added a first-class `PhoenixError::Conflict`
(plus `ErrorClass::Conflict`, client-error classification, and an HTTP **409** mapping)
and used it at the version check. The classifier maps it to `InvalidInput` rather than a
security class, so run diagnostics do not cry "denied" over a lost race.

The test also hardcoded `base_version: 2` while the test itself performs three writes
that each bump the version. It now reads the live version, asserts the stale variant is
**409**, and asserts the current variant is **201** - a stronger test than before.

### 19.4-19.5 The bigger one: local mode denied everything (`streaming`, `sse`)

Both streaming tests returned **403**. The cause was not the tests:

* `stream_message` and `wait_thread_run` require `Threads:Execute`.
* `RbacPolicy::allows` returns `false` for **any** unauthenticated principal.
* `AuthState::resolve` returned `Principal::anonymous()` whenever no credential was
  presented.

So on a default local server - no bearer token, `auth.enabled = false` - **every
permission-gated route was dead**, including sending a message and streaming the answer.
`memory_owner_for_principal` already documents the intended behaviour
("the static service token and local unauthenticated mode operate on the single local
workspace"), but the principal carrying it had no roles.

Repair: `Principal::local_operator()` - a `Service`-kind principal holding `Owner` - is
returned when authentication is disabled **and** no `server.api_token` is configured.
It is a machine-trust principal, so `can_own_resources()` stays false and the workspace
owner remains `local-user`, which is the owner every existing local record already uses
(no data is orphaned by this change). When a token *is* configured the middleware still
answers 401, and `resolve` stays anonymous, so the protection test still passes.

### 19.6 `phoenix-identity` tests had never compiled

Separate finding: `cargo test -p phoenix-identity` failed to build at all -
`"runs:cancel".parse::<Permission>()` had no `FromStr`. Implemented
`FromStr for Permission` (`resource:action`, wildcards rejected because one `Permission`
cannot mean "all actions", and silently widening a grant is the wrong default for an
authorization type). **26/26 pass** now.

### 19.7 Verified end to end on the running server

```
POST /api/threads                                  → 201
POST /api/threads/{id}/runs/stream {"content":"..."} → 200 text/event-stream
  data: {"type":"started","run_id":"run_..."}
  data: {"type":"context_fragments","fragments":[system 2954B, memory 59B, skills 2157B, history 28B]}
  data: {"type":"text_delta","text":"Hello! I"}
  ...
  data: {"type":"completed","message_id":"msg_...","run_id":"run_..."}
GET /api/threads/{id}/messages                     → 200, both the user and assistant turns persisted
```

That is SSE streaming, context assembly and turn persistence proven together - a
capability that was returning 403 twenty minutes earlier.