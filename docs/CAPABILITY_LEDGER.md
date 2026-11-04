# The capability ledger

The single durable backend for every capability added to Phoenix for Alpha backend
parity. This document covers the contract, the schema, the route modules that use it,
the recovery procedure, and how to build, run and debug it on Windows.

---

## 1. Why one ledger

Alpha's frontend drives dozens of small capability surfaces - completion scopes,
enterprise RFCs and releases, harness bundles, perpetual project loops, subagent
batches, arena runs, kanban boards, multimodal requests. They differ in *behaviour*,
not in *storage shape*: each is a named collection of records with a lifecycle state,
a monotonic version and a payload.

Giving each one its own trait and adapter would multiply the storage surface without
adding a guarantee. Instead there is one contract (`phoenix-storage::capability_ledger`)
with the four guarantees every capability needs:

| Guarantee | Mechanism |
|---|---|
| Owner isolation | every statement filters `owner_id`; repositories are obtained through `scoped_to(owner)` |
| Optimistic concurrency | `put(..., expected_version)` refuses a stale write instead of overwriting |
| Replayable history | `append_event` with a per-record monotonic `seq` and a UNIQUE index |
| Durability | SurrealDB `SCHEMAFULL` tables with `CHANGEFEED 30d` |

Fail-closed is part of the contract: if the ledger is not configured, routes answer
**503** with `"durable": false`. There is no fallback to SQLite and no in-memory
substitute, per the storage rule in `crates/platform/storage/phoenix-storage-surrealdb/src/lib.rs`.

---

## 2. Schema

Defined once in `crates/platform/storage/phoenix-storage-surrealdb/src/schema.rs` (idempotent
`DEFINE ... IF NOT EXISTS`, applied when the engine opens) and mirrored as a reversible
migration in `migrations/surreal/`:

```
capability_doc
  collection   string      logical namespace, validated [a-z0-9_]
  record_id    string      caller id, unique per (owner, collection)
  owner_id     string
  state        string      lifecycle state, meaning owned by the capability
  version      int         starts at 1, +1 per successful write
  body_json    string      capability payload (opaque by design)
  thread_id    option<string> denormalized query key for thread-scoped records
  created_at   datetime
  updated_at   datetime
  UNIQUE INDEX (owner_id, collection, record_id)
  INDEX        (owner_id, collection, state)
  INDEX        (owner_id, collection, thread_id, updated_at)

capability_doc_event
  event_id     string      UNIQUE
  collection   string
  record_id    string
  owner_id     string
  seq          int         1..n per record
  kind         string
  body_json    string
  at           datetime
  UNIQUE INDEX (owner_id, collection, record_id, seq)
```

`body_json` is a JSON *string* on purpose. The ledger owns durability, ordering and
isolation; each capability owns its payload shape, so a capability can evolve its body
without a schema migration. `thread_id` is an optional denormalized projection, kept in
sync by both ledger write paths. It lets the batch list query filter by owner, collection
and thread before applying the requested limit; the canonical batch payload remains in
`body_json`.

### Is the ledger a second database?

No. It is a table pair inside the same SurrealDB datastore the rest of Phoenix uses.
Where a capability already has a typed repository with stronger semantics, the route
uses that repository instead of duplicating it - `/api/scheduled-tasks` writes through
`ScheduledJobRepository`, run cancellation goes through `RunRepository`, and apex
sessions are read from the ledger by `routes/apex.rs` itself.

---

## 3. Route modules

All under `crates/hosts/phoenix-api/src/routes/parity/`, merged by `parity::router()`.

| Module | Capability | Collections |
|---|---|---|
| `completion.rs` | acceptance contract, tasks, gates, dispatches, finalization | `completion_scope` |
| `projects.rs` | perpetual loop, meta-compiler, self-config, RSI, AVO | `project_perpetual`, `project_meta_compiler`, `project_self_config`, `project_rsi`, `project_avo` |
| `harness.rs` | bundles, candidates, promotions, active pointer, run controls | `harness_bundle`, `harness_candidate`, `harness_experience`, `harness_run_control`, `harness_active` |
| `scheduled.rs` | `/api/scheduled-tasks` compatibility over the job repository + blueprints | `scheduled_blueprint` |
| `office.rs` | company board/attendance/KPIs, multimodal requests, arena | `company_board`, `company_attendance`, `multimodal_request`, `arena_config`, `arena_profile`, `arena_run` |
| `surfaces.rs` | handoffs, task routing, jobs, missions, MCP config, mods, evolution ledger, group runs, memory actions, provider config, peers, scenarios, anomalies, run artifacts | `bot_handoff`, `bot_task_routing`, `background_job`, `mission`, `mcp_server`, `mod_command`, `mod_hold`, `evolution_ledger_entry`, `group_run`, `peer_event`, `subagent_scenario`, `supervision_anomaly`, `run_artifact_archive`, `model_provider`, ... |
| `peer_network.rs` | peer identity/pairing/invites (via `PeerRepository`), trust, auto-reply, conversations, messages, transcripts, agent card, inbound messages | `peer_trust`, `peer_auto_reply`, `peer_conversation`, `peer_message`, `peer_discovery_run`, `peer_github_publish`, `peer_remote_pairing` |
| `intelligence.rs` | state, mode, capabilities, inventory, experts (via the expert catalog), journal, replay, regressions, snapshots, investigations, paging, health, difficulty | `intelligence_mode`, `ops_page` |
| `autonomy.rs` | sentinel run, signals, reports, analytics, escalations, kinds | `sentinel_report`, `sentinel_signal`, `sentinel_escalation` |
| `missions_ext.rs` | mission detail, guarded transitions, threads, artifacts, observations, acceptance, events | `mission` (shared with `surfaces.rs`) |
| `evolution_ext.rs` | candidate create/benchmark/gate/rollback, identity, update check/apply/skip/recover | `evolution_candidate`, `evolution_identity`, `evolution_update_check` |
| `company_ops.rs` | org bootstrap/pause/resume, executive digest, work discovery, strategy replan, transfers, retro, production line, kanban sync + check-in, channels, attendance pulse/heal/roll-call, archetypes | `company_org`, `company_production_line`, `company_channel`, `company_channel_message`, `company_evolution_journal`, `company_retrospective` (+ the shared `company_board`, `company_attendance`) |
| `arena_ext.rs` | arena estimate, run create/detail/resume/stop/delete, pairings, scoring cards, winner | `arena_run`, `arena_config` (shared with `office.rs`) |
| `mods_ext.rs` | mod chain, UI cards, audit export, state, hold approve/reject, command runs, mod detail | `mod_registry`, `mod_audit` (+ shared `mod_hold`, `mod_command`) |
| `integrations.rs` | Lark install → configure → credentials → authorise lifecycle | `integration_lark` |
| `mcp_ext.rs` | MCP config replace/patch, server update/delete, cache reset | `mcp_server`, `mcp_cache_reset` |
| `channels_ext.rs` | channel providers, runtime config, connect/restart requests, connection removal | `channel_runtime`, `channel_action` |
| `agents_ext.rs` | agent definition create/read/update/delete and consistency check | `agent_definition` |
| `workflows_ext.rs` | workflow plan versions and runs (runtime tables), replan requests, triggers | `workflow_plan`, `workflow_run_request` |Shared helpers in `parity/mod.rs`: `ledger_for` (owner-scoped, 503 when absent),
`mutate`/`mutate_with_state` (read-modify-write under the version, one retry on a lost
race, 409 if it loses twice), `transition` (state guard + journal in one call),
`record_json`, `map_error` (storage error to HTTP status).

### Method use

Handlers are registered with an explicit HTTP method each (`get`, `post`, `put`).
A path the frontend calls with a method this backend does not serve answers **405**,
which is a correct and distinguishable answer rather than a silent 404.

---

## 4. Reversible migrations

| File | Purpose |
|---|---|
| `migrations/surreal/0072_capability_ledger.up.surql` | creates both tables, fields and indexes (idempotent) |
| `migrations/surreal/0072_capability_ledger.down.surql` | drops both tables and their data |
| `migrations/surreal/0076_capability_thread_query.up.surql` | adds and backfills an indexed thread lookup projection; leaves payloads and journals intact |
| `migrations/surreal/0076_capability_thread_query.down.surql` | removes only the lookup index and projection; canonical records remain |

Apply:

```powershell
surreal sql --endpoint http://127.0.0.1:8000 --ns phoenix --db phoenix --file migrations\surreal\0072_capability_ledger.up.surql
surreal sql --endpoint http://127.0.0.1:8000 --ns phoenix --db phoenix --file migrations\surreal\0076_capability_thread_query.up.surql
```

Revert only the thread lookup projection (non-destructive to canonical records):

```powershell
surreal sql --endpoint http://127.0.0.1:8000 --ns phoenix --db phoenix --file migrations\surreal\0076_capability_thread_query.down.surql
```

Revert the original ledger schema (destructive - take a backup first):

```powershell
surreal sql --endpoint http://127.0.0.1:8000 --ns phoenix --db phoenix --file migrations\surreal\0072_capability_ledger.down.surql
```

`crates/platform/storage/phoenix-storage-surrealdb/tests/capability_ledger.rs` contains an up -> down ->
up test that proves the down migration removes the data and the up migration restores a
usable, uniquely-indexed schema.

---

## 5. Recovery

Three levels, in increasing cost. All assume the datastore directory
(`phoenix.surrealdb/`) or a configured remote endpoint.

### 5.1 Table-level export (routine, non-destructive)

```powershell
# Records only. Pipe to file and checksum it.
surreal sql --ns phoenix --db phoenix --pretty `
  --file migrations\surreal\export_capability.sql > capability-export-$(Get-Date -f yyyyMMdd-HHmm).json

# then, when needed, re-create rows from that JSON with the adapter's own put path
# (never a raw INSERT: it would bypass version and journal invariants)
```

`migrations/surreal/export_capability.sql` is:

```sql
SELECT * FROM capability_doc;
SELECT * FROM capability_doc_event ORDER BY at ASC;
```

### 5.2 Journal replay (bounded by the 30-day CHANGEFEED window)

```sql
SHOW CHANGES FOR TABLE capability_doc SINCE d'2026-10-01T00:00:00Z' LIMIT 1000;
SHOW CHANGES FOR TABLE capability_doc_event  SINCE d'2026-10-01T00:00:00Z' LIMIT 1000;
```

Use this to reconstruct a record's history after an accidental delete inside the
retention window. Outside it, only a datastore backup helps.

### 5.3 Datastore backup and restore

The SurrealDB crate ships a checksummed backup writer
(`phoenix-storage-surrealdb/src/backup.rs`, tested by `tests/backup.rs`). Back up the
whole datastore before any `down` migration or datastore upgrade:

```powershell
cargo test -p phoenix-storage-surrealdb --test backup   # proves the backup code path
# production backup command: see docs/SURREALDB_LOCAL_SETUP.md ("Backup and restore")
```

Restore is: stop the service, replace `phoenix.surrealdb/` with the backup, start, then
`GET /api/health` and `GET /api/completion/health` to confirm the ledger answers.

### 5.4 If the ledger is unreachable

Every parity route answers **503** with `{"backend":"surrealdb","durable":false}`.
That is the designed behaviour: the frontend can show "capability unavailable" instead
of receiving an empty list that looks like real data. Do not "fix" it by enabling a
second store.

---

## 6. Build, run and debug on Windows

Prerequisites: the Rust toolchain pinned by `rust-toolchain.toml`, and the workspace
dependencies already vendored under `target/`.

```powershell
# build (debug)
cargo build -p phoenix-cli

# build (release)
cargo build --release -p phoenix-cli

# run the API service
.\target\debug\phoenix.exe serve

# with verbose logs for the ledger and the parity routes
$env:RUST_LOG = "phoenix_api=debug,phoenix_storage_surrealdb=debug,phoenix_storage=info"
$env:RUST_BACKTRACE = "1"
.\target\debug\phoenix.exe serve
```

Checks and tests that cover this work:

```powershell
cargo check -p phoenix-storage -p phoenix-storage-surrealdb
cargo check -p phoenix-api
cargo test  -p phoenix-storage-surrealdb --test capability_ledger
cargo test  -p phoenix-api
```

Engine selection and datastore location are configuration, not code: see
`docs/SURREALDB_LOCAL_SETUP.md` and `phoenix.toml`.

Debugging tips specific to this work:

- A parity route returning 503 means `Extras::capability_ledger` was not supplied by
  the composition that built the router - check the serve path, not the handler.
- A 409 with `version_conflict` is expected under concurrent writes; the helper retries
  once, so a persistent 409 means a real conflicting writer.
- `SELECT * FROM capability_doc WHERE collection = 'completion_scope'` is the fastest
  way to see what a capability actually persisted.

---

## 7. Limitations (kept visible)

1. **State-only surfaces.** `projects.rs` (meta-compiler, self-config, RSI, AVO),
   `office.rs` multimodal requests and `surfaces.rs` free-probe/local-health record and
   advance state; they do **not** execute model work. Responses carry `state_only` or
   `executor: "unconfigured"` and the parity matrix marks them accordingly.
2. **No background worker yet.** Queued `multimodal_request`, `background_job` and
   `model_free_probe` records have no consumer process. A lifecycle worker that claims
   them (lease + retry + terminal state) is not implemented. The sentinel
   (`autonomy.rs`) detects such queues; it does not drain them.
3. **Group runs** have durable records and cancellation, but nothing dispatches them;
   group execution still belongs to the swarm runtime.
4. **Response shapes** are Phoenix-native and documented in code; they are not a
   byte-for-byte copy of Alpha's Pydantic models. Any field the frontend requires that
   is absent must be added on the Phoenix side.
5. **Not behaviourally verified.** At the time of writing, the workspace was not built
   or run after these modules were added (the session was scoped to implementation).
   Route registration is measured; runtime behaviour is not.
---

## 8. Plugin and crate inventory

The parity routes are **core API**, not pluggable contributions. A declarative plugin
package (see `docs/PLUGIN_REGISTRY.md`) can register tools and, through
`Extras::plugin_routes`, its own independently authenticated router - it cannot register
or replace a parity route, and it cannot reach the ledger except through a tool that the
operator enabled with the matching permission.

Crates in the dependency path of this work:

| Crate | Role in this work |
|---|---|
| `phoenix-storage` | owns the contract: `capability_ledger::{CapabilityLedger, LedgerRecord, LedgerEvent, RecordWithEvents}`, validation, page-size limits |
| `phoenix-storage-surrealdb` | the only adapter: `SurrealCapabilityLedger`, the `capability_doc` / `capability_doc_event` schema, the reversible migration pair, the backup module used by the recovery procedure |
| `phoenix-api` | `AppState::capability_ledger`, `Extras::capability_ledger`, per-request scoping in the `ScopedAppState` extractor, `routes/parity/*` |
| `phoenix-identity` | `Principal`; `memory_owner_for_principal` turns it into the ledger's `owner_id` |
| `phoenix-core` | `PhoenixError` (error-to-status mapping), `EventId`, `RunId`, `GoalId` |
| `phoenix-scheduler` | the consumer side of `ScheduledJobRepository`, which `/api/scheduled-tasks` now shares |
| `phoenix-automations` | runs submitted by scheduled jobs; unchanged, but the compatibility surface feeds the same jobs |
| `phoenix-channels` | `ChannelManager`, read by `/api/channels/connections` |
| `phoenix-plugins` | plugin host and health checker carried on `Extras`; unaffected by these routes |

Capability ownership boundaries: the ledger never interprets a payload, so a capability
that later graduates to a typed repository (as `scheduled` and `runs` already have) can
move without changing the HTTP contract - the route keeps its shape and swaps its store.
