# Phoenix end-to-end runbook (agent-e2e branch)

How to run the full stack — Rust API + agent loop + SurrealDB + browser UIs — from a
clean checkout of `feature/agent-e2e`.

## 1. Backend on the SurrealDB primary runtime

```powershell
# from the repo root
Copy-Item phoenix.toml.example phoenix.toml   # then edit:
```

Minimal `phoenix.toml` for a SurrealDB-backed local runtime:

```toml
default_model = "default-chat"

[server]
bind = "127.0.0.1"
port = 8181

[auth]
enabled = false

[database]
engine = "surreal"          # SurrealDB primary runtime
url = "phoenix.db"          # SQLite stays open for un-ported surfaces + migration source

[database.surreal]
namespace = "phoenix"
database = "phoenix"
path = "phoenix.surrealdb"  # embedded SurrealKV directory; or endpoint = "ws://127.0.0.1:8000"

[[providers]]
id = "openrouter"
enabled = true
kind = "open_ai_compatible"
base_url = "https://openrouter.ai/api/v1"
api_key = "env:OPENROUTER_API_KEY"

[[models]]
id = "default-chat"
provider = "openrouter"
model = "openai/gpt-4o-mini"
```

(Ollama works keyless instead: `kind = "ollama"`, `base_url = "http://127.0.0.1:11434"`,
`model = "llama3.2"` or any pulled tag.)

Start and verify:

```powershell
cargo run -p phoenix-cli -- serve
# log line: "the SurrealDB primary engine is on"

curl http://127.0.0.1:8181/api/live    # {"status":"ok"}
curl http://127.0.0.1:8181/api/ready   # {"status":"ready",...} — probes SurrealDB too
```

What runs on SurrealDB in this mode: threads/transcripts, runs + event journals,
tasks + goals, memory, approvals, identity/ownership, usage, audit, automations,
scheduled jobs, session search, context windows, goal contracts.
What still uses the SQLite compatibility store: workforce bots/swarms, session peer
registry, routing-decision telemetry, projects/boards, and the SQLite-only CLI
commands.

## 2. Migrating an existing SQLite installation

```powershell
cargo run -p phoenix-cli -- migrate-surreal
```

Reads `phoenix.db` read-only, copies mapped tables into the configured engine,
archives unmapped tables as `legacy_row`, prints per-table counts. Stop the server
first when the engine is a local directory the server owns.

## 3. Served browser UI (no extra process)

```powershell
cd apps/web
npm install
npm run build        # -> dist/, served by the Rust server
```

- `http://127.0.0.1:8181/` — the workspace UI (chat with streaming, run inspector,
  approvals, workforce, automations, memory)
- `http://127.0.0.1:8181/react.html` — the secondary React application

## 4. Operator UI (Next.js, separate process)

```powershell
cd apps/frontend
pnpm install
pnpm dev             # http://localhost:3000, relays /api/* to 127.0.0.1:8181
```

Optional env: `PHOENIX_API_URL` (default `http://127.0.0.1:8181`),
`PHOENIX_API_TOKEN` (when `[server] api_token` is set on the backend).

## 5. Smoke test

With the server running and a provider key exported:

```bash
./scripts/e2e-smoke.sh http://127.0.0.1:8181
```

Covers: probes, model catalog, thread creation, a full streamed chat turn (SSE),
transcript persistence, run journal, memory write, goal+task creation, the
thread-scoped cancel route, and the served UI assets.

## 6. Storage tests (no Surreal server needed)

```powershell
cargo test -p phoenix-storage-surrealdb   # embedded engines only
```
