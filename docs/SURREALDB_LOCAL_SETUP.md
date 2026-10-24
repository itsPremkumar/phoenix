# SurrealDB local setup: what runs today

**Status checked:** 2026-10-24 against `phoenix.toml.example`,
`crates/phoenix-cli/src/serve.rs`, `crates/phoenix-cli/src/exec.rs`,
`crates/phoenix-cli/src/memory.rs`, `crates/phoenix-storage-surrealdb/src/config.rs`
and `apps/frontend/next.config.mjs`.

This page separates two things that are easy to confuse:

1. the **complete local Phoenix runtime** (the API, the operator UI, threads, runs,
   tasks, auth and automations), which runs either fully on SQLite
   (`engine = "sqlite"`) or on the **SurrealDB primary runtime**
   (`engine = "surreal"`); and
2. the **standalone SurrealDB memory CLI**, which opens `[database.surreal]`
   directly regardless of the engine setting.

With `engine = "surreal"` the agent loop's durable state — threads, transcripts,
runs, tasks, goals, memory, approvals, identity, usage, audit, automations and
scheduled jobs — is stored in SurrealDB through the backend-neutral repository
seams. The surfaces whose repositories have not been ported yet (workforce
bots/swarms, the session peer registry, routing decisions, projects) keep the
SQLite compatibility store, which stays open underneath; the same is true of the
SQLite-only CLI commands. Nothing writes SQLite *silently*: the split is stated
here, in the example configuration, and in the server log line that names the
engine when it starts.

## What works today

| Surface | Backend | Status |
| --- | --- | --- |
| `phoenix serve`, `/api/*`, the operator UI, `engine = "sqlite"` | SQLite | Supported local alpha |
| `phoenix serve`, `/api/*`, `engine = "surreal"` | SurrealDB (agent-loop state) + SQLite (un-ported surfaces) | Hybrid primary runtime; cutover with `phoenix migrate-surreal` |
| `phoenix exec` and the SQLite-backed CLI commands | SQLite | Refuse to run when `database.engine = "surreal"` |
| `phoenix memory surreal status\|list\|write\|recall\|forget\|graph` | SurrealDB local store or server | Standalone memory slice |
| `phoenix migrate-surreal` | SQLite → SurrealDB | Copies the compatibility database into the engine |
| `apps/frontend` memory view | The Phoenix API | Reads the routes the runtime actually serves |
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

## 2. Run the server on the SurrealDB primary runtime

Set the engine under `[database]` and configure the engine under
`[database.surreal]` (path for an embedded SurrealKV directory, or endpoint for a
SurrealDB server over WebSocket):

```toml
[database]
engine = "surreal"
url = "phoenix.db"          # still the migration source + un-ported surfaces

[database.surreal]
namespace = "phoenix"
database = "phoenix"
path = "phoenix.surrealdb"  # or: endpoint = "ws://127.0.0.1:8000"
```

Then start the runtime the same way:

```powershell
cargo run -p phoenix-cli -- serve
```

The log names the engine when it opens (`the SurrealDB primary engine is on`),
and `/api/health` and `/api/ready` probe it: a failing SurrealDB engine turns
both answers 503.

To carry an existing SQLite installation across:

```powershell
cargo run -p phoenix-cli -- migrate-surreal
```

The command reads `phoenix.db` read-only, copies the mapped tables into the
engine, archives unmapped tables as `legacy_row` recovery data, and reports the
per-table counts. Stop `phoenix serve` first when the engine is a local
directory it owns.

What the SurrealDB runtime does **not** cover yet (these keep the SQLite
compatibility store): workforce bots and swarms, the session peer registry,
routing-decision telemetry, projects and boards, resumable-root-chat detection
(interrupted SurrealDB runs are reconciled to failed/cancelled at startup), and
the SQLite-only CLI commands, which still refuse to run under
`engine = "surreal"`:

```text
this Phoenix command still requires the SQLite-backed runtime; SurrealDB command
coverage is partial and no silent SQLite fallback is allowed
```

See [`SURREALDB_RUNTIME_GAP_INVENTORY.md`](SURREALDB_RUNTIME_GAP_INVENTORY.md)
for the surface-by-surface inventory, and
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

The memory view is therefore a view of the **served runtime's** store. It does
not display the standalone SurrealDB memory slice. Showing that slice in the UI
requires the API to use the SurrealDB repository first, which is the blocked
cutover above.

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

## 8. Known client/runtime gaps outside the memory view

These are current route and payload mismatches, not SurrealDB cutover blockers.
They are documented so a working memory view is not mistaken for a fully
connected operator UI.

- `apps/frontend/src/lib/goals.ts` still targets the old gateway families
  `GET/POST /api/goals/contracts`, `POST /api/goal-integrity/audit` and
  `GET/POST /api/missions`. The Rust API serves `/api/goals`, goal tasks, plans
  and projections, not those contract/mission/integrity resources.
- `apps/frontend/src/lib/runs.ts` still calls thread-scoped run detail, event,
  cancel, message and regenerate routes the Rust API does not serve. The served
  run surface is primarily `/api/runs/{run_id}` plus
  `/api/threads/{thread_id}/runs/{run_id}/` followed by `usage`,
  `workspace-changes`, `events/summary`, `verification`, `feedback` or `join`.
  There is no run-messages or regenerate-prepare route. `listThreadRuns` is
  served but returns `id`, `state`, `tokens_in` and `tokens_out`, while the
  client maps `run_id`, `status` and `total_*`.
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
