# SurrealDB local setup: what runs today

**Status checked:** 2026-10-27 against `phoenix.toml.example`,
`crates/hosts/phoenix-cli/src/serve.rs`, `crates/hosts/phoenix-cli/src/exec.rs`,
`crates/hosts/phoenix-cli/src/memory.rs`, `crates/platform/storage/phoenix-storage-surrealdb/src/config.rs`,
`crates/platform/storage/phoenix-storage-surrealdb/src/repair_repository.rs`,
`crates/hosts/phoenix-api/src/lib.rs`, and
`apps/frontend/next.config.mjs`.

This page separates the partially migrated server runtime from standalone
SurrealDB CLI commands. `phoenix serve` now opens the selected SurrealDB
repositories and injects them into a growing set of server and agent seams.
However, the server still constructs the SQLite `Store`, `AppState` retains it,
and many API handlers still call it directly or use it as a compatibility
fallback. Selecting SurrealDB therefore does **not** yet prove that every route
or background worker uses SurrealDB. Treat the primary-database migration as
incomplete until each route has an explicit repository path and the remaining
SQLite paths fail visibly in Surreal mode.

## Connection modes (read this first)

Phoenix has exactly one database authority and two ways to reach it. Configure one
of them under `[database.surreal]`, or through the matching environment variables.

| Mode | Configure | Who owns the data | Processes |
| --- | --- | --- | --- |
| Embedded | `path = "phoenix.surrealdb"` | Phoenix, in a SurrealKV directory | **Exactly one** |
| Shared server | `endpoint = "ws://host:8000"` + `username`/`password` | A SurrealDB server | Many |

### Local setup is one command, and it starts by itself

```powershell
phoenix service install     # installs the program and registers autostart
phoenix service status      # running, healthy, and how many starts it has made
phoenix doctor              # storage.open, schema version, records
```

With `path` configured there is nothing else to install or start: the datastore is a
directory that `phoenix serve` opens before it binds the port, so the service that
starts at logon is also the thing that starts the database. The supervisor restarts
the server (and reopens the store) when it fails, and the store's lock is released
when the process exits. `install` copies the program to a stable location, so a
rebuild or `cargo clean` does not break autostart.

**Embedded.** The SurrealKV engine takes an exclusive OS lock on its directory. Only
`phoenix serve` (or its supervisor) may hold it; a second Phoenix process — `phoenix
doctor`, a CLI read command, a scheduled job — cannot open it at the same time and
says so:

```text
the local datastore is in use by another process: another Phoenix process is using
the embedded datastore at `...` (gave up after 6 attempt(s)) ...
```

That message is expected, not corruption. Phoenix retries the open for a few seconds
with backoff, so a restart racing a shutdown succeeds instead of crash-looping. To
work with the data while the server runs, use the authenticated HTTP API, or switch
to a shared server.

**Shared server.** A SurrealDB server owns the datastore; Phoenix, its CLI and its
supervisors all connect over WebSocket. This is the recommended production shape.

```toml
[database.surreal]
namespace = "phoenix"
database = "phoenix"
endpoint = "ws://127.0.0.1:8000"
username = "root"
password = "env:PHOENIX_SURREAL_PASSWORD"
```

Start a server and point Phoenix at it:

```powershell
surreal start --user root --pass "$env:PHOENIX_SURREAL_PASSWORD" `
  --bind 127.0.0.1:8000 rocksdb://.phoenix/surreal
phoenix doctor
```

Phoenix retries the connection for about eighteen seconds, so a server that is still
starting (or a container that is still coming up) is not a startup failure. A
non-loopback endpoint must use `wss://` and credentials; plaintext remote connections
and credentials embedded in the URL are refused.

### Environment configuration

These override the TOML keys, for containers and service managers:

| Variable | Overrides |
| --- | --- |
| `PHOENIX_SURREAL_ENDPOINT` | `endpoint` (clears a configured `path`) |
| `PHOENIX_SURREAL_PATH` | `path` (clears a configured `endpoint`) |
| `PHOENIX_SURREAL_NAMESPACE` | `namespace` |
| `PHOENIX_SURREAL_DATABASE` | `database` |
| `PHOENIX_SURREAL_USERNAME` | `username` |
| `PHOENIX_SURREAL_PASSWORD` | `password` |

Setting both `PHOENIX_SURREAL_ENDPOINT` and `PHOENIX_SURREAL_PATH` is refused rather
than resolved by precedence. `username` and `password` accept `env:NAME`, `$NAME`,
`${NAME}` and `file:/path` references; an unset reference is a startup error, not an
empty credential.

`phoenix doctor` reports `storage.open` and names which of the two modes is in use.

## What works today

| Surface | Backend | Status |
| --- | --- | --- |
| `phoenix serve`, `/api/*`, the operator UI | SurrealDB repositories for injected domains; SQLite compatibility `Store` remains open and is still used by unported routes | Partial migration; not the complete SurrealDB runtime |
| `phoenix exec` and most SQLite-backed CLI commands | SQLite | Refuse to run when `database.engine = "surreal"` |
| `phoenix repair queue\|resolve` | Configured engine | Reads and resolves repair handoffs in SQLite or SurrealDB; there is no active repair-attempt producer |
| `phoenix usage` | Configured engine | CLI reads selected repository; server model usage sink records through the selected usage repository |
| `phoenix insights` | Configured engine | Reads usage records from SQLite or SurrealDB |
| `phoenix trace <thread>` | Configured engine | Replays run events from SQLite or SurrealDB |
| `phoenix audit list|show` | Configured engine | Reads audit events from SQLite or SurrealDB |
| `phoenix jobs list\|show\|runs\|pause\|remove` | Configured engine | SurrealDB schedule inspection/maintenance; CLI add/resume are refused in Surreal mode |
| Server automation scheduler | Selected `AutomationRepository` | The server claims and runs due automations through the selected repository and `AgentRunner`; the executor still uses SQLite for unported operations |
| `phoenix automations list\|add\|show\|enable\|disable\|remove\|runs` | Configured engine | SurrealDB schedule management; CLI run-now is refused in Surreal mode |
| `phoenix memory surreal status\|list\|write\|recall\|forget\|graph` | SurrealDB local store or server | Standalone memory slice |
| `apps/frontend` memory view | The Phoenix API and selected memory repository | Semantic rows include additive subject–predicate–object relationship edges; other API families may still hit SQLite paths |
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

To select this exact config file from another working directory, set
`PHOENIX_CONFIG` first. For local Rust/API diagnostics, set `RUST_LOG`; the
default filter is `phoenix=info,tower_http=info`.

```powershell
$env:PHOENIX_CONFIG = (Resolve-Path .\phoenix.toml).Path
$env:RUST_LOG = "phoenix=debug,tower_http=info"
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

Inspect the plugin inventory in another terminal:

```powershell
cargo run -p phoenix-cli -- plugins list
```

For an installed external plugin with a catalog pin, verify its source before
launching it:

```powershell
cargo run -p phoenix-cli -- plugins verify phoenix.example.plugin
```

The command accepts `--root` and `--catalog` when the plugin is outside the
default local plugin directory. Linked Rust plugins are registered by the
application composition in `crates/hosts/phoenix-cli/src/setup.rs` or
`crates/hosts/phoenix-cli/src/serve.rs`; their manifests declare stable IDs,
categories, dependencies and requested permissions. Their host configuration
belongs in `phoenix.toml` under `[plugins."<plugin-id>"]`. External process
plugins instead live in their own directory with `plugin.toml` and should be
catalog-verified when a catalog pin is available.

## 2. Current SurrealDB server migration status

`phoenix serve` branches on `database.engine`: it opens `SurrealRepositories`
for Surreal mode and selects typed repositories for memory, conversations, runs,
tasks, usage, audit and other implemented domains. The server also opens the
SQLite `Store` because `AppState` and `AgentRunner` still require it for
compatibility and unmigrated calls. Several API handlers continue to call
`state.store` directly. SurrealDB is the selected primary repository set, but it
is not yet the exclusive source of truth for every served feature. A write through
an unported SQLite path can disagree with a read through the Surreal repository.
Avoid moving production data through this partial cutover until the route
inventory is closed.

To exercise the currently wired Surreal repository paths locally, use an
isolated data directory and a disposable SQLite compatibility file:

```toml
[database]
url = ".phoenix/compatibility.sqlite3"
engine = "surreal"

[database.surreal]
namespace = "phoenix"
database = "phoenix"
path = ".phoenix/local.surrealdb"
```

Then run `cargo run -p phoenix-cli -- serve` and verify each feature against
its route-level repository entry before relying on it. This is a migration
exercise profile; it does not make unported SQLite operations safe for real
data.

`phoenix exec` and many SQLite-only CLI commands still fail closed when
SurrealDB is selected. The repair queue and resolve commands are among the
repository-backed exceptions; they do not establish full agent execution
parity. The standalone memory CLI is another explicit SurrealDB capability:

```text
this Phoenix command still requires the SQLite-backed runtime; SurrealDB command
coverage is partial and no silent SQLite fallback is allowed
```

That fail-closed behavior is the target, but it is not yet enforced by every
server route. `AppState`, `AgentRunner`, the task scheduler, automation
execution and many route handlers still hold or call the SQLite `Store`; use the
gap inventory to identify which routes have moved to selected repositories.
See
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
  own it at a time: stop `phoenix serve` before a CLI command opens the same path,
  and do not run two `phoenix memory surreal` commands concurrently.
- The served process and the standalone CLI read the same `[database.surreal]`
  settings, so they share a datastore only when that datastore is a server
  (`endpoint`); with an embedded `path` they take turns.
- If you point `[database.surreal].endpoint` at a server, that server owns the
  data; stop treating the local path as authoritative.
- `[database].engine` must be `"surreal"`. Phoenix refuses to start on any other
  engine rather than silently falling back.

## 4. What the browser memory view reads

`apps/frontend/src/lib/memory.ts` calls the routes served by
`crates/hosts/phoenix-api/src/routes/memory.rs`:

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

- SurrealDB-backed `phoenix serve` starts and selects Surreal repositories for
  implemented domains, but full exclusive SurrealDB operation is not complete.
- The browser has no SurrealDB driver and must not get one; the Rust API is the
  only database client.
- The standalone CLI slice covers status, list, write, hybrid recall, bounded
  graph expansion and forget. It does not expose the full memory taxonomy,
  consolidation, preferences, backup/restore or the cognitive API through
  SurrealDB.
- Chat, auth, tasks, goals, automations and other API families still have
  SQLite `Store` call sites to port or explicitly reject before exclusive
  SurrealDB operation can be claimed.
- Injected Surreal conversation, run-inspection, queue, audit-read, and scheduled-job
  repositories are selected by the live server composition. Their presence does
  not prove that every route uses them; direct SQLite paths remain a cutover gap.
- Conversation persistence now includes permission mode and session-name metadata;
  the schema backfills existing Surreal threads to the conservative `default` mode
  and enforces unique session names (the repository rejects empty names). The CLI
  thread commands use these repositories for list/show/archive/delete/import/export.
  Cross-session peer and message-plane persistence has a SurrealDB repository and
  repository-backed API/CLI/agent seams; other direct Store operations remain a
  cutover gap.

- `phoenix_api::AppState`, `AgentRunner`, runtime executors, tooling setup, and
  multiple API route families still depend directly on the SQLite `Store`. The
  configured SurrealDB engine can start the application, but these remaining
  paths mean it cannot yet guarantee one durable authority for every operation.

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
