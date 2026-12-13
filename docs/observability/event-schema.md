# Phoenix event schema

**Status:** contract for structured log events (Task 0.1 of the observability
hardening plan).
**Source:** `docs/superpowers/plans/2026-12-05-observability-hardening.md`.
**Scope:** every `tracing` event emitted by Phoenix hosts, plugins and the
frontend debug log. The schema is the target contract; the inventory in
[Current inventory](#current-inventory) records where the code stands today.

## Naming convention

```
phoenix.<subsystem>.<event>
```

- `phoenix` is fixed: it separates Phoenix events from dependency events that
  share the same subscriber (Tokio, `tower_http`, SurrealDB, hyper).
- `<subsystem>` is the emitting domain, not the crate name. It is lower-case
  and stable; moving code between crates must not rename an event. The
  documented subsystems are `startup`, `db`, `api`, `run`, `model`, `tool`,
  `plugin`, `supervisor` and `ui`. `migration` events are emitted by the
  database layer and therefore live under the `db` subsystem
  (`phoenix.db.migration.*`).
- `<event>` is lower-case, dot-separated and describes what happened, not who
  or where: lifecycle verbs (`start`, `finish`, `failed`), point events
  (`retry`, `recovered`, `slow`, `denied`) or decisions (`restart.decision`).
  Never put ids, paths, model names, tool names or counts in the event name;
  those are fields.
- The event name is the message prefix. A short human phrase may follow it, but
  the event name must be the first token so tests and dashboards can match it:

  ```rust
  tracing::info!(
      request_id = %id,
      method = %method,
      route = %route,
      status = status.as_u16(),
      latency_ms = elapsed.as_millis() as u64,
      "phoenix.api.request.completed"
  );
  ```

- Spans use the same namespace: `phoenix.<subsystem>.<operation>` (for example
  `phoenix.api.request`, `phoenix.model.call`, `phoenix.tool.call`). Events
  emitted inside a span inherit its correlation fields; do not repeat them in
  the message text.

### Field naming

| Rule | Example |
|---|---|
| `snake_case`, stable across releases | `request_id`, `run_id`, `latency_ms` |
| Durations end in `_ms` (integer milliseconds) | `phase_ms`, `backoff_ms` |
| Counts end in `_count`; sizes in `_bytes` | `tokens_in`, `args_bytes` |
| Outcome is a closed set: `ok`, `failed`, `denied`, `cancelled`, `skipped` | `outcome = "denied"` |
| Enumerations are lower-case strings, never `Debug` output | `policy = "always"` |
| Optional values are omitted, not logged as `null`/`None` | `table` only for table-scoped queries |

### Correlation fields

The plan requires one correlation id per operation, created once, carried on
the span, and repeated in the HTTP error envelope and every event of that
operation.

| Field | Created by | Present on |
|---|---|---|
| `request_id` | API middleware | every `phoenix.api.*` event, the `http.request` span, the `x-request-id` response header and the error envelope |
| `run_id` | agent runtime | `phoenix.run.*`, and every `model`, `tool` and `plugin` event caused by that run |
| `thread_id` | thread/session store | run, model and tool events that belong to a conversation |
| `session_id` | session store | same as `thread_id` |
| `tool_call_id` | tool dispatch | `phoenix.tool.*` for one invocation |
| `startup_id` | `serve::run` | every `phoenix.startup.*` event of one boot |

## Global forbidden fields

These never appear in a message, a field or a span attribute, not even
truncated. The redactor in `phoenix-security` (`redact.rs`) is the enforcement
point. (Unverifiable: no canary test for planted secrets was located in-tree
at the 2026-12-10 pass.)

| # | Category | Examples that must never be logged |
|---|---|---|
| G1 | API keys and tokens | provider keys, `PHOENIX_API_KEY`, `OPENROUTER_API_KEY`, bearer tokens, anything matching a key prefix such as `sk-` |
| G2 | Auth headers | `authorization`, `proxy-authorization`, `x-api-key`, `x-auth-token` |
| G3 | Cookies | `cookie`, `set-cookie`, `PHOENIX_SESSION_COOKIE`, session ids that double as credentials |
| G4 | Store password | `database.surreal.password`, `PHOENIX_SURREAL_PASSWORD`, credentials embedded in a `ws://user:pass@host` endpoint |
| G5 | Full operator config | the contents of `operator.toml`, `phoenix.toml` or `.env`; a path or a key name is allowed, a dump is not |
| G6 | Prompt text by default | chat messages, system prompts, completions, embedding input, model responses, and tool arguments above `DEBUG` |
| G7 | Raw payloads | request/response bodies, full header maps, SSE chunks, file contents, shell output bodies |

Allowed substitutes: a length (`prompt_bytes`), a hash, a redacted marker
(`args = "<redacted>"`), a count (`messages = 3`), or an allowlisted scalar
(`model = "…"`, `provider = "…"`, `status = 500`).

## Current inventory

The inventory counts `tracing` macro call sites in `crates/**/*.rs`. It is a
baseline of where logging exists today, not a statement that those sites follow
this schema: a minority of sites now use `phoenix.<subsystem>.<event>` naming
(migration and supervisor events below); most do not.

### Command A - the plan's literal command (grouped by file)

```powershell
rg -o 'tracing::(info|warn|error|debug|trace)!' crates --glob '*.rs' |
  ForEach-Object { ($_ -split ':')[0] } |
  Group-Object | Sort-Object Count -Descending
```

Summary of the output:

- **Snapshot 2026-12-10: 784 matches across 196 files.** This inventory is known
  stale; the maintained level census lives in [`level-matrix.md`](level-matrix.md)
  (2026-12-13: 917 macro sites). Rerun Command A to refresh the per-file figures.
- Top files: `crates\hosts\phoenix-cli\src\server\serve.rs` 79,
  `crates\plugins\agents\phoenix-agent\src\lib.rs` 71,
  `crates\hosts\phoenix-supervisor\src\supervisor.rs` 31,
  `crates\hosts\phoenix-cli\src\server\service.rs` 27,
  `crates\plugins\tools\phoenix-mcp-tasks\src\tasks\service.rs` 21,
  `crates\hosts\phoenix-host-composition\src\lib.rs` 20,
  `crates\hosts\phoenix-api\src\lib.rs` 15.

### Command B - crate directory as the subsystem

```powershell
rg -o 'tracing::(info|warn|error|debug|trace)!' crates --glob '*.rs' |
  ForEach-Object { if ($_ -match '([^\\/]+)[\\/]src[\\/]') { $Matches[1] } } |
  Group-Object | Sort-Object Count -Descending
```

- **Snapshot 2026-12-10: 784 matches** (earlier baseline: 748 matches, 83 distinct crate directories;
  the crate split below was not re-run — rerun Command B for current counts).
- Counts include `#[cfg(test)]` modules and vendored code
  (`swiftide-indexing` 15 and `swiftide-core` 3 under
  `crates/plugins/memory/phoenix-graph-engine/vendor`, 18 sites in total in the
  earlier baseline). The per-crate table below is that earlier baseline.

| Subsystem (crate directory) | Sites | Subsystem (crate directory) | Sites |
|---|---:|---|---:|
| phoenix-cli | 118 | phoenix-sandbox-proxy | 4 |
| phoenix-agent | 80 | phoenix-acp | 4 |
| phoenix-supervisor | 34 | phoenix-governance | 4 |
| phoenix-api | 31 | phoenix-api-integrations | 3 |
| phoenix-host-composition | 29 | phoenix-channels | 3 |
| phoenix-config | 21 | phoenix-goals-core | 3 |
| phoenix-orchestrator | 21 | phoenix-api-cognitive | 3 |
| phoenix-mcp-tasks | 21 | phoenix-durable-agent | 3 |
| phoenix-models | 16 | swiftide-core | 3 |
| phoenix-memory-cognition-engine | 16 | phoenix-memory-types | 2 |
| phoenix-runtime | 16 | phoenix-workforce | 2 |
| phoenix-api-parity-peer-ext | 15 | phoenix-api-execution | 2 |
| phoenix-provider-formats | 15 | phoenix-utils | 2 |
| swiftide-indexing | 15 | phoenix-journal | 2 |
| phoenix-model-providers | 14 | phoenix-memory-brain | 2 |
| phoenix-proactive | 14 | phoenix-multimodal | 2 |
| phoenix-api-collaboration | 12 | phoenix-company | 2 |
| phoenix-tools | 11 | phoenix-ai-providers | 2 |
| phoenix-subagents | 10 | phoenix-api-evolution | 2 |
| phoenix-evolution | 9 | phoenix-tui-visual-debug | 2 |
| phoenix-provider-contracts | 9 | phoenix-agent-eye | 2 |
| phoenix-api-company-workforce | 8 | phoenix-projects | 2 |
| phoenix-superagent | 8 | phoenix-research | 2 |
| phoenix-graph-engine | 8 | phoenix-messages | 2 |
| phoenix-goal-engine | 8 | phoenix-web | 2 |
| phoenix-company-workspace | 8 | phoenix-groupchat | 2 |
| phoenix-swarm | 8 | phoenix-storage-artifacts | 2 |
| phoenix-api-parity-rest | 8 | phoenix-fleet | 2 |
| phoenix-memory-service | 7 | phoenix-decisions | 2 |
| phoenix-browser | 7 | phoenix-api-company-core | 2 |
| phoenix-voice | 6 | phoenix-api-governance | 2 |
| phoenix-surreal-engine | 6 | phoenix-bot | 2 |
| phoenix-plugins | 6 | phoenix-api-kernel | 2 |
| phoenix-unified-exec | 6 | phoenix-ai-utils | 1 |
| phoenix-pipeline | 6 | phoenix-session-format | 1 |
| phoenix-mcp | 6 | phoenix-storage-continuity | 1 |
| phoenix-harness | 6 | phoenix-api-parity-ext | 1 |
| phoenix-kanban | 6 | phoenix-storage-facade | 1 |
| phoenix-storage-persistence | 6 | phoenix-sandbox | 1 |
| phoenix-tui | 5 | phoenix-durable-core | 1 |
| phoenix-scheduler | 5 | phoenix-memory-support | 1 |
| | | phoenix-api-core | 1 |

### Level distribution

Maintained in exactly one place: [`level-matrix.md`](level-matrix.md#current-level-distribution)
(2026-12-13: `WARN` 402, `INFO` 279, `ERROR` 120, `DEBUG` 99, `TRACE` 18; 917
total macro sites). Rerun Command A if you need a per-file inventory.

`WARN` being the most common level is the baseline the plan's warning-storm
review focus refers to. A new site must justify its level against
[`level-matrix.md`](level-matrix.md); it must not add to the `WARN` count by
default.

## Event classes

Every table's **Forbidden** column starts with `GLOBAL`, which expands to
G1-G7 above: API keys, auth headers, cookies, store password, full operator
config, prompt text by default and raw payloads.

**Implementation status (2026-12-10):** the `phoenix.startup.*`,
`phoenix.db.*` (non-migration), `phoenix.api.request.*`, `phoenix.run.*`,
`phoenix.model.call.*`, `phoenix.tool.*`, `phoenix.plugin.*` and
`phoenix.ui.*` names below are contract-only — no such named events are
emitted today. Emitted today: the migration events below,
`restart.decision`/`startup.waiting`, the `http.request` span, and prose
startup-phase logs carrying the startup fields. The tables are target schema.

### startup

Subsystem root: `phoenix.startup.*` (contract-only names). `StartupPhaseTracker`
logs `startup_id`, `phase`, `phase_ms`, `total_ms` and `outcome` under prose
messages (`serve.rs:240-266`); no `phoenix.startup.*` event names are emitted.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.startup.begin` | INFO | `startup_id`, `version` | GLOBAL + environment map, config contents |
| `phoenix.startup.phase` | INFO | `startup_id`, `phase`, `phase_ms`, `total_ms`, `outcome` | GLOBAL + file paths of secrets, loaded config |
| `phoenix.startup.ready` | INFO | `startup_id`, `total_ms`, `bind`, `port` | GLOBAL + API token, header map |
| `phoenix.startup.failed` | ERROR | `startup_id`, `phase`, `outcome`, `error_kind`, `total_ms` | GLOBAL + the rejected value when it may be a secret |
| `phoenix.startup.shutdown` | INFO | `reason`, `uptime_ms` | GLOBAL + in-flight prompt text |

Retention relevance: one sequence per boot - keep all; it is the first thing a
bug report needs.

### migration

Subsystem root: `phoenix.db.migration.*` (the migration code lives in the
database layer). `preflight`, `apply.start`, `apply.finish` and `failed` are
emitted today (`connection/mod.rs:352-363,765-797`); `rebaseline` remains
contract-only.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.db.migration.preflight` | INFO | `database_latest`, `binary_latest`, `pending`, `drift` | GLOBAL + full DDL, store endpoint with credentials |
| `phoenix.db.migration.apply.start` | INFO | `version`, `name` | GLOBAL + migration body |
| `phoenix.db.migration.apply.finish` | INFO | `version`, `name`, `duration_ms` | GLOBAL + migration body |
| `phoenix.db.migration.failed` | ERROR | `version`, `error_kind` | GLOBAL + the full DDL statement |
| `phoenix.db.migration.rebaseline` | WARN | `from_version`, `to_version`, `reason` | GLOBAL + data contents |

Retention relevance: rare and audit-critical - keep all, including failures.

### db

Subsystem root: `phoenix.db.*`, emitted by `phoenix-surreal-engine`. None of
the `phoenix.db.*` (non-migration) names below is emitted today (contract-only;
0 hits); connection retries exist in prose form, slow queries and recovery are
not yet named events.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.db.connection.open` | INFO | `endpoint_host`, `namespace`, `database` | GLOBAL + endpoint userinfo, password, full URL with credentials |
| `phoenix.db.connection.retry` | WARN | `attempt`, `retry_in_ms`, `error_kind` | GLOBAL + the error's raw server response if it echoes a statement |
| `phoenix.db.connection.recovered` | INFO | `after_attempts` | GLOBAL |
| `phoenix.db.query.slow` | WARN | `elapsed_ms`, `operation`, `table` | GLOBAL + bound parameters, the full statement, record contents |
| `phoenix.db.query.failed` | ERROR | `operation`, `error_kind` | GLOBAL + the full statement and its parameters |

Retention relevance: retries and slow queries can repeat - rate-limit or
dedupe them; keep one line per recovery.

### api

Subsystem root: `phoenix.api.*`, emitted by `phoenix-api`. The `http.request`
span with `request_id` is implemented (`phoenix-api/src/lib.rs:1657-1669`,
error-envelope attach `:1695`); the `request.started/completed/panicked`
named events remain contract-only (0 hits).

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.api.request.started` | DEBUG | `request_id`, `method`, `route` | GLOBAL + query string, headers, body |
| `phoenix.api.request.completed` | ERROR for 5xx, DEBUG for 4xx, TRACE for 2xx | `request_id`, `method`, `route`, `status`, `latency_ms` | GLOBAL + raw path with ids, query string, headers, body |
| `phoenix.api.request.panicked` | ERROR | `request_id`, `method`, `route` | GLOBAL + the panic payload if it contains user data |
| `phoenix.api.startup.phase` | INFO | `phase` | GLOBAL + config dump |

Notes:

- `/api/live`, `/api/health` and `/api/ready` are excluded above DEBUG; they are
  probes and would otherwise dominate the log.
- `route` is the route template (`/api/bots/{id}`), never the raw path.
- The plan's Task 4.1 interface text says "INFO for 5xx" while its own test
  expects a 500 at ERROR. The level matrix resolves this as ERROR for 5xx,
  following the test and the level policy ("actionable failure").

Retention relevance: the highest-volume class - 2xx stays at TRACE, 4xx at
DEBUG, only 5xx at ERROR. Rotation bounds it; do not raise the baseline.

### run

Subsystem root: `phoenix.run.*`, emitted by the agent runtime.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.run.started` | INFO | `run_id`, `thread_id`, `session_id`, `agent` | GLOBAL + the prompt |
| `phoenix.run.finished` | INFO | `run_id`, `outcome`, `duration_ms` | GLOBAL + the response text |
| `phoenix.run.failed` | ERROR | `run_id`, `error_kind`, `duration_ms` | GLOBAL + the provider response body |
| `phoenix.run.cancelled` | INFO | `run_id`, `reason` | GLOBAL |

Retention relevance: one started/finished pair per run - keep; it is the spine
that ties model and tool events together.

### model

Subsystem root: `phoenix.model.*`, emitted by `phoenix-models`. Task 5.1.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.model.call.start` | DEBUG | `provider`, `model`, `attempt`, `fallback` | GLOBAL + prompt, messages, tools, API key, base URL |
| `phoenix.model.call.end` | INFO | `provider`, `model`, `latency_ms`, `tokens_in`, `tokens_out`, `cost_micros`, `attempt`, `fallback`, `outcome` | GLOBAL + prompt, completion, embeddings |
| `phoenix.model.call.failed` | WARN | `provider`, `model`, `error_kind`, `status_code`, `attempt` | GLOBAL + the provider's raw error body if it echoes the request |
| `phoenix.model.fallback` | WARN | `from_model`, `to_model`, `reason` | GLOBAL |

Retention relevance: one line per call at INFO end - keep the metadata; prompt
and response text never enter the log, even at TRACE.

### tool

Subsystem root: `phoenix.tool.*`, emitted by `phoenix-tools`. Task 5.2.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.tool.call` | INFO | `tool`, `risk`, `approval`, `duration_ms`, `outcome` | GLOBAL + file contents, command output |
| `phoenix.tool.arguments` | DEBUG | `tool`, `args_bytes`, `arguments` (redacted, at most 512 chars) | GLOBAL + unredacted arguments, secrets inside arguments |
| `phoenix.tool.denied` | WARN | `tool`, `reason` | GLOBAL + the requested arguments |
| `phoenix.tool.result` | TRACE | `tool`, `outcome`, `truncated`, `result_bytes` | GLOBAL + unbounded result bodies (truncate before logging) |

Retention relevance: per call - keep the metadata line; arguments are DEBUG and
result bodies TRACE, both off by default.

### plugin

Subsystem root: `phoenix.plugin.*`, emitted by `phoenix-plugins`. Task 6.1.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.plugin.activate.start` | INFO | `plugin` | GLOBAL + plugin config contents |
| `phoenix.plugin.activate.finish` | INFO | `plugin`, `duration_ms`, `outcome` | GLOBAL |
| `phoenix.plugin.failed` | ERROR | `plugin`, `error_kind` | GLOBAL + the plugin's config values |
| `phoenix.plugin.routes.mounted` | INFO | `count` | GLOBAL |

Retention relevance: one sequence per activation - keep.

### supervisor

Subsystem root: `phoenix.supervisor.*`, emitted by `phoenix-supervisor`.
`restart.decision` and `startup.waiting` are emitted (`supervisor.rs:164,734`);
`server.started`, `crash_loop`, `recovery` and `stopping` remain contract-only.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.supervisor.server.started` | INFO | `pid`, `attempt` | GLOBAL + the child's environment (it contains the API token) and full command line |
| `phoenix.supervisor.restart.decision` | INFO | `attempt`, `exit_code`, `terminal`, `policy`, `backoff_ms` | GLOBAL + the child's raw output |
| `phoenix.supervisor.startup.waiting` | DEBUG | `elapsed_s`, `grace_s`, `log_age_s`, `cap_s` | GLOBAL |
| `phoenix.supervisor.crash_loop` | ERROR | `attempts`, `exit_code`, `window_s` | GLOBAL + a summary assembled from untrusted child output |
| `phoenix.supervisor.recovery` | INFO | `action`, `detail` | GLOBAL + the contents of a file being repaired |
| `phoenix.supervisor.stopping` | INFO | `reason` | GLOBAL |

Retention relevance: restart decisions are low-volume and essential - keep;
`startup.waiting` repeats every 30 s at most and is DEBUG.

### ui

Subsystem root: `phoenix.ui.*` — contract-only names (0 hits in `frontend/`).
The frontend debug log is a bounded (200-entry), redacted in-memory log with
`info`/`warn`/`error` levels (`frontend/src/lib/debug-log.ts:22,44`); no
forwarding to tracing was located.

| Event | Level | Required fields | Forbidden |
|---|---|---|---|
| `phoenix.ui.error` | ERROR | `kind`, `message` | GLOBAL + prompt text, tokens, full URL with query |
| `phoenix.ui.rejection` | WARN | `kind`, `message` | GLOBAL + the rejected value if it may contain user data |
| `phoenix.ui.api.failure` | WARN | `method`, `status`, `request_id`, `path` | GLOBAL + request/response body, headers, query string |
| `phoenix.ui.debug` | DEBUG | `message` | GLOBAL + `localStorage`/session contents |

Retention relevance: the browser ring buffer keeps 200 entries and is not
written to disk by default; forwarding to the service log must stay at WARN or
above for failures only.

## Adding an event - checklist

1. Pick the subsystem root and a name that describes the occurrence, not the
   call site.
2. Assign the level from [`level-matrix.md`](level-matrix.md); a hot-path site
   is DEBUG or lower, or is rate-limited.
3. List the required fields in the table above (add a row if the event is new).
4. Prove no forbidden value can reach it: every field that can carry external
   text goes through the `phoenix-security` redactor, and a canary test asserts
   a planted fake secret is absent from captured output (no such canary test
   was located in-tree at the 2026-12-10 pass).
5. Keep the message short; never `format!` a payload into it.
