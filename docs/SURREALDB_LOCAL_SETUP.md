# SurrealDB local setup: what runs today

**Status checked:** 2026-10-23 against `phoenix.toml.example`,
`crates/phoenix-cli/src/serve.rs`, `crates/phoenix-cli/src/exec.rs`,
`crates/phoenix-cli/src/memory.rs`, `crates/phoenix-storage-surrealdb/src/config.rs`
and `apps/frontend/next.config.mjs`.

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
| `phoenix exec` and the SQLite-backed CLI commands | SQLite | Refuse to run when `database.engine = "surreal"` |
| `phoenix memory surreal status\|list\|write\|recall\|forget\|graph` | SurrealDB local store or server | Standalone memory slice |
| `apps/frontend` memory view | The Phoenix API (SQLite today) | Reads the routes the runtime actually serves |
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

The same fail-closed rule applies to SQLite-backed CLI commands:

```text
this Phoenix command still requires the SQLite-backed runtime; SurrealDB command
coverage is partial and no silent SQLite fallback is allowed
```

That is deliberate. Selecting SurrealDB must not leave half the application
writing SQLite while the operator believes it is on SurrealDB.

The runtime is blocked on real work, not a flag: `AppState`, `AgentRunner`, the
task scheduler, automation execution, recovery, usage accounting and many route
handlers still hold a concrete SQLite `Store`. See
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

## 6. Current limits

- Full SurrealDB-backed `phoenix serve` is not available.
- The browser has no SurrealDB driver and must not get one; the Rust API is the
  only database client.
- The standalone CLI slice covers status, list, write, hybrid recall, bounded
  graph expansion and forget. It does not expose the full memory taxonomy,
  consolidation, preferences, backup/restore or the cognitive API through
  SurrealDB.
- Chat, auth, tasks, goals, automations, usage and most other API families still
  need their SQLite `Store` calls ported before the startup gate can be removed.
