# Durable MCP Tasks

Phoenix can track work submitted to an MCP server when that server exposes ordinary
submit, status, and cancel tools. Phoenix persists the remote task handle in its primary
SurrealDB database, then polls and applies retryable cancellation requests in a hosted
worker. Existing MCP servers without a task contract keep their current synchronous call
behavior.

## Configuration

The following is illustrative; replace the command and tool names with the server's actual
contract:

```toml
[database]
engine = "surreal"

[server]
max_in_flight_runs = 128

[tools.mcp_tasks]
enabled = true
poll_interval_seconds = 5
lease_seconds = 30
max_concurrent_polls = 16
max_poll_backoff_seconds = 300
tracking_degraded_after_errors = 3

[[tools.mcp_servers]]
id = "research"
command = "your-mcp-server.exe"
args = []
enabled = true
allowed_tools = ["start_research", "get_task", "cancel_task"]
trust = "full"

[tools.mcp_servers.task_tools]
submit_tool = "start_research"
status_tool = "get_task"
cancel_tool = "cancel_task"
```

`tracking_degraded_after_errors` controls when list/detail responses set
`tracking_degraded`, matching Alpha's configurable 1–100 threshold (default 3).

`submit_tool` receives the original tool arguments and must return JSON containing
`task_id`. The status and cancel tools receive `{"task_id":"<remote id>"}` and must
return JSON containing that same `task_id` and one of `submitted`, `working`,
`input_required`, `completed`, `failed`, or `cancelled` in `status`. Optional fields are
`result`, `result_preview`, `result_truncated`, `result_artifact`, `input_required`,
`error`, `error_code`, and `poll_after_seconds`. `input_required` status requires an
`input_required` payload. Tool results may be JSON text or MCP `structuredContent`.

The task worker requires SurrealDB and at least one enabled MCP server with this contract.
Configuration validation bounds polling to 1–3600 seconds, leases to 5–3600 seconds,
concurrency to 1–128, and maximum backoff to 24 hours. Submit calls use Phoenix's normal
tool authorization. Background status/cancel calls retain Phoenix's MCP trust and spend
checks. Owner and thread identities come from the authenticated runtime, never from the
remote tool arguments.

`server.max_in_flight_runs` bounds Agent runs admitted through the durable API, browser
start paths, and direct `execute_turn` calls in one Phoenix process (1–4096, default 128).
Admission refuses excess durable runs with HTTP 429 before creating a run record. MCP
notification delivery recognizes this specific refusal, does not spend a delivery attempt,
and defers with persisted exponential capacity backoff up to the worker's configured
maximum. Since the refusal creates no run row, the same deterministic run ID remains safe
to retry. Direct `execute_turn` callers receive the same typed capacity error and hold a
permit for the whole bounded turn.

## API

- `GET /api/threads/{thread_id}/mcp-tasks?limit=50` lists owner-scoped tasks.
- `GET /api/threads/{thread_id}/mcp-tasks/{task_id}` returns task details and bounded
  result/diagnostic fields.
- `POST /api/threads/{thread_id}/mcp-tasks/{task_id}/cancel` persists a cancellation
  request for the running worker. It returns `503` when the worker is unavailable.

When a status poll or cancellation commits a terminal state, and when a task is first
persisted already terminal, SurrealDB writes one owner-scoped `mcp_task` notice to the
existing operator inbox in the same transaction.
The deterministic notice ID and task lease make a successful transition replay-safe;
the inbox cannot report delivery if the task transition rolls back. The notice contains
the task name, server, terminal status, and bounded failure detail, not the remote task
result payload.

After Phoenix composes the authenticated Agent runner, the durable notification worker
also dispatches an idempotent run into the originating thread. It persists the stable run
ID before observing subsequent progress, defers while the run is active, retries failures
with bounded exponential backoff, defers capacity pressure without spending a retry, and
dead-letters permanent or exhausted failures. The in-app inbox notice remains available
independently of Agent delivery. A restarted worker recovers pending notifications and
observes a previously recorded run instead of intentionally creating another one.

The initial submit tool response contains Phoenix's local `task_id`, `status`, and
`task_name`; clients use that local ID in these routes. Each row is scoped by authenticated
owner and thread. Poll/cancel claims use SurrealDB transactions and updates are fenced by
the worker lease owner and expiry.

## Migration and recovery

`migrations/surreal/0073_mcp_tasks.up.surql` creates the schema idempotently. Phoenix also
defines the same schema when opening its SurrealDB repository. To apply manually on Windows:

```powershell
surreal sql --endpoint http://127.0.0.1:8000 --ns phoenix --db phoenix --file migrations\surreal\0073_mcp_tasks.up.surql
surreal sql --endpoint http://127.0.0.1:8000 --ns phoenix --db phoenix --file migrations\surreal\0075_mcp_task_notifications.up.surql
```

Before rolling back, stop Phoenix and create a database backup. The down migration removes
the task table and permanently deletes local task handles; remote tasks remain on their
servers and must be reconciled there. Restore the backup to recover Phoenix-side handles,
then restart Phoenix with the matching MCP server configuration. A failed submission
recording attempts remote cancellation and logs if compensation also fails; an external
server outage can still leave an untracked remote task.

## Current verification state

The Agent notification lifecycle and SurrealDB integration cases are present in source but
have not been compiled or run, following the current code-first instruction. Do not treat
this implementation as production-verified until backend build, SurrealDB integration,
MCP lifecycle tests, and frontend API contract checks pass.
