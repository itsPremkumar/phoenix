# SurrealDB local setup: what runs today

**Status checked:** 2026-10-24 against `phoenix.toml.example`,
`crates/phoenix-cli/src/serve.rs`, `crates/phoenix-cli/src/exec.rs`,
`crates/phoenix-cli/src/memory.rs`, `crates/phoenix-storage-surrealdb/src/config.rs`,
`crates/phoenix-storage-surrealdb/src/repair_repository.rs` and
`apps/frontend/next.config.mjs`.

This page separates two things that are easy to confuse:

1. the **complete local Phoenix runtime** (the API, the operator UI, threads, runs,
   tasks, auth and automations), which is SQLite-backed today; and
2. the **standalone SurrealDB memory slice**, which is usable from the CLI but is
   not wired into `phoenix serve` or the browser UI.

Do not describe the second as full SurrealDB support. `phoenix serve` refuses it
on purpose rather than silently writing SQLite.

## What works today

| Surface | Backend | Status |
| --- | --- | --- |
| `phoenix serve`, `/api/*`, the operator UI | SQLite | Supported local alpha |
| `phoenix exec` and most SQLite-backed CLI commands | SQLite | Refuse to run when `database.engine = "surreal"` |
| `phoenix repair queue\|resolve` | Configured engine | Reads and resolves repair handoffs in SQLite or SurrealDB; there is no active repair-attempt producer |
| `phoenix usage` | Configured engine | SQLite and SurrealDB repository paths; server-side recording remains SQLite until serve is ported |
| `phoenix insights` | Configured engine | Reads usage records from SQLite or SurrealDB |
| `phoenix trace <thread>` | Configured engine | Replays run events from SQLite or SurrealDB |
| `phoenix audit list|show` | Configured engine | Reads audit events from SQLite or SurrealDB |
| `phoenix jobs list\|show\|runs\|pause\|remove` | Configured engine | SurrealDB schedule inspection/maintenance; no dispatch |
| `phoenix jobs add\|resume` | SQLite runtime | SurrealDB refuses these because `phoenix serve` cannot dispatch Surreal jobs yet |
| `phoenix automations list\|add\|show\|enable\|disable\|remove\|runs` | Configured engine | SurrealDB schedule management; no execution |
| `phoenix automations run` / `phoenix cron run` | SQLite runtime | SurrealDB refuses execution until the AgentRunner runtime is wired |
| `phoenix memory surreal status\|list\|write\|recall\|forget\|graph` | SurrealDB local store or server | Standalone memory slice |
| `apps/frontend` memory view | The Phoenix API (SQLite today) | Semantic rows include additive subject–predicate–object relationship edges; API persistence still follows the served runtime |
| Browser connecting to SurrealDB directly | None | There is no frontend database driver |

## 1. Run the supported local stack

Use the example configuration and keep the SQLite engine:

```powershell
Copy-Item phoenix.toml.example phoenix.toml
```

In `phoenix.toml`:

```toml
[database]
url = "phoenix.db"
engine = "sqlite"
```

Set a provider and model, then start the runtime:

```powershell
cargo run -p phoenix-cli -- serve
```

The default listener is `http://127.0.0.1:8181`. Check it before opening the UI:

```powershell
Invoke-RestMethod http://127.0.0.1:8181/api/health
```

Run the operator UI in a second terminal:

```powershell
cd apps/frontend
pnpm install --frozen-lockfile
pnpm dev
```

The UI listens on `http://127.0.0.1:3000`. The browser never calls the runtime
directly: every `/api/*` request goes through the Next.js relay in
`apps/frontend/src/app/api/[...path]/route.ts`, which reads the server-side
`PHOENIX_API_URL` variable. Its default is already
`http://127.0.0.1:8181`, so the two commands above need no extra environment
variable. To use another runtime address:

```powershell
$env:PHOENIX_API_URL = "http://127.0.0.1:8181"
pnpm dev
```

On Windows, `./scripts/dev-web.ps1` starts both processes and stops them
together.

## 2. Why `database.engine = "surreal"` does not start the server

`phoenix serve` checks the engine before opening anything:

```text
database.engine = 'surreal' is not yet supported by the complete Phoenix runtime;
this build still opens SQLite for threads, runs, identity, tasks, automations, and
API memory routes. Set database.engine = 'sqlite' to run the complete current alpha.
The standalone SurrealDB engine and memory repository are being integrated behind
explicit parity gates; Phoenix will not silently write SQLite when SurrealDB is selected.
```

Most SQLite-backed CLI commands also fail closed when SurrealDB is selected. The repair queue and resolve commands are among the repository-backed exceptions; they do not enable agent execution against SurrealDB:

```text
this Phoenix command still requires the SQLite-backed runtime; SurrealDB command
coverage is partial and no silent SQLite fallback is allowed
```

That is deliberate. Selecting SurrealDB must not leave half the application
writing SQLite while the operator believes it is on SurrealDB.

The runtime is blocked on real work, not a flag: `AppState`, `AgentRunner`, the
task scheduler, automation execution, recovery, provider usage persistence and many route
handlers still hold a concrete SQLite `Store`. `phoenix usage` can read the Surreal usage
repository, but this does not mean server-side usage recording is wired to it. See
[`SURREALDB_RUNTIME_GAP_INVENTORY.md`](SURREALDB_RUNTIME_GAP_INVENTORY.md) for the
surface-by-surface inventory, and
[`PHOENIX_AGENT_MEMORY_SURREALDB_IMPLEMENTATION_PLAN.md`](PHOENIX_AGENT_MEMORY_SURREALDB_IMPLEMENTATION_PLAN.md)
for the cutover plan.

## 3. Use the standalone SurrealDB memory CLI

The CLI slice opens `[database.surreal]` directly. It does not read or write the
SQLite database, and it is available even while `[database].engine` stays
`"sqlite"`.

```toml
[database]
url = "phoenix.db"
engine = "sqlite"

[database.surreal]
namespace = "phoenix"
database = "phoenix"
path = "phoenix.surrealdb"
# Or connect to a SurrealDB server instead of owning a local directory:
# endpoint = "ws://127.0.0.1:8000"
# username = "root"
# password = "env:PHOENIX_SURREAL_PASSWORD"
```

`path` and `endpoint` are mutually exclusive. When both are unset, Phoenix
derives `phoenix.surrealdb` from `[database].url` rather than opening the SQLite
file as a SurrealKV directory. The first command creates the directory if
needed, applies the idempotent schema and writes the schema marker.

Build once, then run the commands below. `phoenix` means the built binary; the
equivalent from the repository is `cargo run -p phoenix-cli -- ...`.

### Check the connection and schema marker

```powershell
phoenix memory surreal status
```

It prints the embedded engine version, namespace and database after a real
health check.

### Write a memory

`owner` is required. `scope` defaults to `workspace`; `memory-type` defaults to
`semantic`. `--tag` is repeatable.

```powershell
phoenix memory surreal write "The operator prefers local models" `
  --owner local-user `
  --scope workspace `
  --memory-type semantic `
  --summary "Local-model preference" `
  --tag preference `
  --tag local
```

The command stores the record and a deterministic local embedding. No network
call and no API key are involved in this write.

### List, recall and walk the graph

```powershell
phoenix memory surreal list --owner local-user --scope workspace --limit 100
phoenix memory surreal recall "local models" --owner local-user --scope workspace --limit 10
phoenix memory surreal graph <record-id> --owner local-user --scope workspace --limit 25
```

`recall` runs hybrid lexical plus vector retrieval and records a retrieval
trace. `graph` walks one bounded, owner- and scope-scoped hop.

### Forget a record

```powershell
phoenix memory surreal forget <record-id> --owner local-user
```

Forget removes the owner's record together with its derived vector and graph
edges. A record that is not found for that owner exits with an error instead of
reporting success.

### Ownership and process rules

- The embedded store is a local SurrealKV **directory**. Only one process may
  own it at a time. Do not run two `phoenix memory surreal` commands against the
  same path concurrently.
- The served Phoenix process currently cannot use that directory as its primary
  database, so the CLI slice and `phoenix serve` do not share it.
- If you point `[database.surreal].endpoint` at a server, that server owns the
  data; stop treating the local path as authoritative.
- Keep `[database].engine = "sqlite"` while you are also running the served
  application. The standalone CLI does not need the engine switched.

## 4. What the browser memory view reads

`apps/frontend/src/lib/memory.ts` calls the routes served by
`crates/phoenix-api/src/routes/memory.rs`:

| UI action | Route |
| --- | --- |
| Read facts | `GET /api/memory/facts` |
| Read status and tier counts | `GET /api/memory/status` |
| Read the cognitive overview | `GET /api/memory/cognitive/overview` |
| Recall | `POST /api/memory/cognitive/recall` |
| Working memory | `GET/POST/DELETE /api/memory/cognitive/working` |
| Episodic memory | `GET/POST/DELETE /api/memory/cognitive/episodic` |
| Semantic memory | `GET/POST/DELETE /api/memory/cognitive/semantic` |
| Procedural memory | `GET/POST/DELETE /api/memory/cognitive/procedural` |
| Prospective memory | `GET /api/memory/prospective` and `POST .../{id}/complete|cancel` |
| Consolidate | `POST /api/memory/cognitive/consolidate` |
| Reconcile | `POST /api/memory/cognitive/reconcile` |
| Reload | `POST /api/memory/reload` |

The UI reports only values the server sends. A missing tier count renders as
unknown, not zero; a missing health claim is not drawn as healthy. A route the
runtime does not serve becomes a `501` with a reason from the relay, so an
unimplemented surface is unavailable rather than an empty store.

The `local_items` field in `/api/memory/status` is currently derived from a
one-row probe (`list(scope, 1)`), so it is 0 or 1 rather than a total. The
memory view keeps it in the typed contract but does not render it as a count;
use the tier counts and the loaded facts list as the measured views.

The memory view is therefore a view of the **served runtime's** store. Its
semantic relationship edges are projected from the returned, owner/scope-filtered
semantic rows; they are not a view of the standalone SurrealDB memory slice. The
served runtime still uses SQLite until the cutover gate described above is
completed.

## 5. Verification checklist

```powershell
# Runtime
Invoke-RestMethod http://127.0.0.1:8181/api/health

# Memory routes used by the UI
Invoke-RestMethod http://127.0.0.1:8181/api/memory/status
Invoke-RestMethod http://127.0.0.1:8181/api/memory/facts

# Standalone SurrealDB slice
phoenix memory surreal status
phoenix memory surreal write "setup check" --owner local-user --tag setup
phoenix memory surreal recall "setup check" --owner local-user

# Frontend contract tests and typecheck
cd apps/frontend
pnpm test
pnpm typecheck
```

The memory client tests pin the exact routes, verbs, payloads and envelopes:
`apps/frontend/src/lib/memory.test.mjs` and
`apps/frontend/src/lib/memory-status.test.mjs`.

## 6. Back up and restore SurrealDB

The database-level `phoenix backup`, `phoenix backup describe`, and
`phoenix restore` commands select the engine from `[database].engine`. This is
separate from the `phoenix memory surreal` subcommands. SurrealDB backup creates
a directory containing `phoenix.surreal.dump` and a checksummed manifest; restore
verifies the manifest and imports the snapshot into the datastore configured in
`[database.surreal]`.

With a stopped Phoenix process and the local Surreal path configured:

```powershell
phoenix backup .\backups\phoenix-surreal
Get-Content .\backups\phoenix-surreal\phoenix.surreal.manifest
```

To restore safely, keep the backup directory and configure a separate, new target
path before running restore:

```toml
[database]
engine = "surreal"

[database.surreal]
path = ".phoenix/restored.surrealdb"
```

Then run:

```powershell
phoenix restore .\backups\phoenix-surreal
```

The restore integration test exercises this separate-target flow and checks a
restored record on non-Windows platforms. Keep the original datastore until the
restored application has been checked. `phoenix serve` still refuses SurrealDB
in the current alpha, so these commands operate the configured Surreal datastore
independently of the served SQLite runtime.

## 7. Current limits

For the route-by-route persistence boundary, current server wiring, adapter
coverage, and dependency-aware implementation order, see
[`SURREALDB_RUNTIME_GAP_INVENTORY.md`](SURREALDB_RUNTIME_GAP_INVENTORY.md).
That inventory is the working checklist for completing the full runtime cutover;
the repository adapters below are not sufficient evidence by themselves.

- Full SurrealDB-backed `phoenix serve` is not available.
- The browser has no SurrealDB driver and must not get one; the Rust API is the
  only database client.
- The standalone CLI slice covers status, list, write, hybrid recall, bounded
  graph expansion and forget. It does not expose the full memory taxonomy,
  consolidation, preferences, backup/restore or the cognitive API through
  SurrealDB.
- Chat, auth, tasks, goals, automations, usage and most other API families still
  need their SQLite `Store` calls ported before the startup gate can be removed.
- Injected Surreal conversation, run-inspection, queue, audit-read, and scheduled-job
  repository slices have focused integration coverage, but the live server does not
  select them yet. A passing injected-repository test does not enable
  `database.engine = "surreal"` for `phoenix serve`.
- Conversation persistence now includes permission mode and session-name metadata;
  the schema backfills existing Surreal threads to the conservative `default` mode
  and enforces unique session names (the repository rejects empty names). The CLI
  thread commands use these repositories for list/show/archive/delete/import/export.
  Cross-session peer and message-plane persistence has a SurrealDB repository and
  repository-backed API/CLI/agent seams; the current server still supplies SQLite,
  and other direct Store operations remain a cutover gap.

- `phoenix_api::AppState`, `AgentRunner`, runtime executors, tooling setup, and
  multiple API route families still depend directly on the SQLite `Store`. The
  configured SurrealDB engine cannot serve the application until those runtime
  dependencies and their route behavior are ported and wired together.

## 8. Known client/runtime gaps outside the memory view

These are current route and payload mismatches, not SurrealDB cutover blockers.
They are documented so a working memory view is not mistaken for a fully
connected operator UI.

- `apps/frontend/src/lib/goals.ts` still targets the old gateway families
  `GET/POST /api/goals/contracts`, `POST /api/goal-integrity/audit` and
  `GET/POST /api/missions`. The Rust API serves `/api/goals`, goal tasks, plans
  and projections, not those contract/mission/integrity resources.
- The run client now maps the Rust run-list wire names (`id`, `state`,
  `tokens_in`, `tokens_out`) and uses the served owner-scoped detail and cancel
  routes. Run events and usage use the thread-scoped inspection routes; run
  messages use `GET /api/runs/{run_id}/messages`, which verifies run ownership
  before reading messages through the configured conversation repository. There
  is still no regenerate-prepare route in the Rust API.
- `apps/frontend/src/lib/threads-ext.ts` has several payload/response
  mismatches:
  - `POST /api/threads/search` requires `q` and caps `limit` at 200; the client
    sends no `q` and pages by 500 with `offset`, which the server ignores.
  - `PATCH /api/threads/{id}` reads top-level `title`/`workspace`; the client
    sends `{metadata: {title}}`, which is ignored.
  - `POST /api/threads/{id}/branches` requires `{name, parent_id?, state?}`;
    the client sends `{message_id, title}` and expects a new `thread_id`.
  - `POST /api/threads/{id}/move` expects `{workspace?, title?}`; the client
    sends `{project_id}`.
  - `POST /api/threads/{id}/compact` returns
    `{thread_id, compacted: <count>, summary}`; the client reads missing
    removed/preserved counters and reports zero.
  - `GET /api/threads/{id}/token-usage` returns `tokens_in`/`tokens_out`; the
    client expects `total_input_tokens`/`total_output_tokens` and a context
    percentage.
