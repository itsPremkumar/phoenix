# Phoenix Observability and Debugging Hardening Plan

> **Point-in-time document (2026-12-05).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make every important Phoenix subsystem diagnosable from its own output - startup, recovery, database, API, agent, model calls, tools, plugins, supervisor and UI - with structured, correlated, redacted and bounded logging, so any bug can be found and fixed from the logs alone.

**Architecture:** Phoenix already has `phoenix-observability` (metrics, OTLP exporter, dashboard, EventBus), a `tracing` subscriber in `phoenix-cli::init_tracing` (with a `tokio-console` feature), startup phase spans in `serve.rs`, rotating supervisor logs, and structured error envelopes with correlation ids. This plan hardens that foundation instead of replacing it: one event schema, one correlation id propagated everywhere, explicit level policy, redaction by construction, bounded volume, and a test for each contract.

**Tech Stack:** Rust 1.99.1, `tracing`/`tracing-subscriber` (compact + JSON), `tower-http`, `console-subscriber` (feature `tokio-console`), OTLP exporter in `phoenix-observability`, SurrealDB 4.0.1 client over WebSocket (external server only), TypeScript/React frontend.

**Spec:** `PHOENIX_BOTTLENECKS.md` (Phase 2 "make startup bounded and diagnosable") and `config/qa/status.json` (generated inventory).

## Global Constraints

- **Secrets never enter a log field.** `phoenix.toml`, `.env`, `operator.toml`, API keys, auth headers, session cookies and store passwords are never logged, not even truncated. Prompt and tool-argument text is `debug`-level, shortened and off by default.
- **Bounded volume.** Every new INFO/DEBUG site must be either rate-limited, sampled, or behind a level that is off in production. Log rotation (`[service] log_max_bytes`, `log_max_files`) stays in force.
- **Structured, not formatted.** `tracing::info!(field = %value, "message")` with stable field names; no secrets interpolated into the message.
- **One correlation id.** A request/run id is created once, put on the span, and appears in both the response error and every log line for that operation.
- **No embedded database** in any test or diagnostic tool; integration tests use an isolated namespace on the external SurrealDB.
- **No feature deletion:** existing log lines may change level or gain fields, but no diagnostic surface is removed.
- **Build memory:** `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`, one cargo command at a time.

## Level policy (applies to every task)

| Level | Use | Examples |
|---|---|---|
| `ERROR` | Actionable failure; a human must act | startup aborted, migration drift, DB unreachable after retries, run failed permanently |
| `WARN` | Degraded but continuing, or a self-repair that will repeat | embedder fallback, legacy pointer repaired, retry succeeded after failure |
| `INFO` | Lifecycle milestones, once per transition | server listening, migration applied, plugin activated, run started/finished |
| `DEBUG` | Per-call detail for a developer | request completed, model call params (redacted), supervisor decision inputs |
| `TRACE` | Payload-level detail, never on by default | tool result bodies, SSE chunks |

Never log at `INFO` inside a hot loop. A site that can fire more than once per second must be `debug`, rate-limited, or counted in metrics instead.

## Review Focus

Failure modes the tasks must pin, most likely first:

1. **Secret leakage** through a new field (an error carrying a URL with credentials, a header map, a config dump). Pin with a canary test that plants a fake secret and asserts it never appears in captured output.
2. **Unbounded log growth** from a hot-path INFO or a repeating warning. Pin with a volume budget test.
3. **Correlation mismatch:** the id in the HTTP error does not match the id in the log line. Pin by asserting equality from one captured request.
4. **Logging latency** in a hot path (synchronous file writes, `format!` of huge payloads). Pin by logging only summaries and by keeping the writer async.
5. **Warning storms hiding the real error** (the thousands of repeated model-authority repairs are the live example). Pin with a dedupe test.

---

## Phase 0: Contract and baseline

### Task 0.1: Define the event schema and level matrix

**Files:**
- Create: `docs/observability/event-schema.md`
- Create: `docs/observability/level-matrix.md`

**Interfaces:**
- Produces: the naming convention `phoenix.<subsystem>.<event>` and the required-field table per event class (startup, migration, db, api, run, model, tool, plugin, supervisor, ui).

- [ ] **Step 1: Inventory current targets**
Run: `rg -o 'tracing::(info|warn|error|debug|trace)!' crates --glob '*.rs' | Sort-Object Count -Descending` (PowerShell: `rg ... | Group-Object | Sort-Object`).
Expected: a table of subsystem -> site count written into the schema doc.
- [ ] **Step 2: Write both docs**
For each event class: event name, level, required fields, forbidden fields (secrets), retention relevance.
- [ ] **Step 3: Commit**
```bash
git add docs/observability
git commit -m "docs(observability): define the event schema and level matrix"
```

### Task 0.2: A log-contract test harness

**Files:**
- Create: `crates/platform/observability/phoenix-observability/src/capture.rs` (test-only capture layer)
- Test: same file

**Interfaces:**
- Produces: `fn capture<F: FnOnce()>(f: F) -> Vec<CapturedEvent>` where `CapturedEvent { level: Level, target: String, fields: BTreeMap<String, String>, message: String }`. Keep the module available to the whole workspace (a normal `pub` module, not `#[cfg(test)]`) so other crates' test modules can use it through their existing dev-dependency on `phoenix-observability`.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn capture_records_structured_fields() {
    let events = capture(|| tracing::info!(run_id = "r1", "hello"));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].fields["run_id"], "r1");
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-observability -j 1`
Expected: FAIL - `capture` does not exist.
- [ ] **Step 3: Implement**
A `tracing_subscriber::Layer` that stores events in a thread-local `Vec`; scoped init with `set_default`.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/platform/observability/phoenix-observability
git commit -m "test(observability): add a structured log capture harness"
```

---

## Phase 1: Correlation ids end to end

### Task 1.1: One correlation type in the core

**Files:**
- Create: `crates/kernel/phoenix-core/src/correlation.rs`
- Modify: `crates/kernel/phoenix-core/src/lib.rs`
- Test: `crates/kernel/phoenix-core/src/correlation.rs`

**Interfaces:**
- Produces:
```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Correlation {
    pub request_id: String,
    pub run_id: Option<String>,
    pub thread_id: Option<String>,
    pub session_id: Option<String>,
    pub tool_call_id: Option<String>,
}
impl Correlation { pub fn new() -> Self; pub fn with_run(self, run_id: String) -> Self; }
```

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_new_correlation_has_a_unique_request_id() {
    let a = Correlation::new();
    let b = Correlation::new();
    assert!(!a.request_id.is_empty());
    assert_ne!(a.request_id, b.request_id);
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL - `Correlation` does not exist.
- [ ] **Step 3: Implement**
UUID-based `request_id`; the rest optional.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/kernel/phoenix-core
git commit -m "feat(core): add the correlation id type"
```

### Task 1.2: Propagate it through the API

**Files:**
- Modify: `crates/hosts/phoenix-api/src/lib.rs` (middleware stack)
- Modify: `crates/kernel/phoenix-core/src/error.rs` (the "see server logs for the correlation id" envelope)
- Test: `crates/hosts/phoenix-api/src/lib.rs` (test module)

**Interfaces:**
- Consumes: `Correlation` from Task 1.1.
- Produces: response header `x-request-id`; the span `http.request` carries `request_id`; error envelopes include the same id.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn an_error_response_carries_the_request_id_from_its_span() {
    let response = block_on(router_for_test().oneshot(get("/api/does-not-exist")));
    let header = response.headers().get("x-request-id").unwrap().to_str().unwrap().to_string();
    assert!(captured_events().iter().any(|event| event.fields["request_id"] == header));
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api -j 1`
Expected: FAIL - no `x-request-id`.
- [ ] **Step 3: Implement**
A middleware that reads or creates the id, opens `tracing::info_span!("http.request", request_id = %id, method, path)`, and inserts the header on the response.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/hosts/phoenix-api crates/kernel/phoenix-core
git commit -m "feat(api): propagate one correlation id through spans, logs and error envelopes"
```

---

## Phase 2: Startup and recovery

### Task 2.1: Startup phases carry outcome, duration and startup id

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/server/serve.rs` (the `startup_phase!` macro and its call sites)
- Test: `crates/hosts/phoenix-cli/src/server/serve.rs` (test module)

**Interfaces:**
- Produces: each phase event `{ startup_id, phase, phase_ms, total_ms, outcome }` where `outcome` is `ok` or `failed`.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn every_startup_phase_event_names_its_outcome() {
    for event in captured_startup_events() {
        assert!(event.fields.contains_key("startup_id"));
        assert!(event.fields.contains_key("outcome"));
    }
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL - `outcome` missing.
- [ ] **Step 3: Implement**
Generate `startup_id` once at the start of `run`; extend the macro to log `outcome = "ok"` and add an error path that logs `outcome = "failed"` with the cause before returning.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/hosts/phoenix-cli
git commit -m "feat(serve): startup phases report outcome and a startup id"
```

### Task 2.2: Migration preflight and apply are logged with exact versions

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs`
- Test: `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs` (test module)

**Interfaces:**
- Produces: events
  - `db.migration.preflight { database_latest, binary_latest, pending, drift: Option<&str> }` at INFO once per open.
  - `db.migration.apply.start/finish { version, name, duration_ms }` at INFO per migration.
  - `db.migration.failed { version, error_kind }` at ERROR, never the full DDL.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_pending_migration_is_announced_before_it_is_applied() {
    let events = capture(|| block_on(apply_versioned_migrations_with_policy(&db, false))).unwrap();
    let start = events.iter().position(|e| e.message.contains("migration apply start")).unwrap();
    let finish = events.iter().position(|e| e.message.contains("migration apply finish")).unwrap();
    assert!(start < finish);
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-surreal-engine -j 1` (isolated namespace on the external DB).
Expected: FAIL - the events do not exist.
- [ ] **Step 3: Implement**
Add the events around the existing `apply_migration` call sites; the preflight reuses `migration_status`.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/platform/storage/phoenix-surreal-engine
git commit -m "feat(db): log migration preflight, apply and failure with exact versions"
```

### Task 2.3: The supervisor explains every restart decision

**Files:**
- Modify: `crates/hosts/phoenix-supervisor/src/supervisor.rs`
- Test: same file (test module)

**Interfaces:**
- Produces: `supervisor.restart.decision { attempt, exit_code, terminal, policy, backoff_ms }` at INFO on restart and `supervisor.startup.waiting { elapsed_s, grace_s, log_age_s, cap_s }` at DEBUG at most once per 30 s while progress-extending.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_terminal_exit_is_reported_as_terminal() {
    let decision = restart_decision(&Exit { code: Some(crate::EXIT_SCHEMA_INCOMPATIBLE), signal: None, ran: Duration::from_secs(1) }, RestartPolicy::Always);
    assert!(!decision.restart);
    assert!(decision.terminal);
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL - `restart_decision` does not exist.
- [ ] **Step 3: Implement**
Extract the pure decision from `should_restart_for`; log it at the call site.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/hosts/phoenix-supervisor
git commit -m "feat(supervisor): log and classify every restart decision"
```

---

## Phase 3: Database and backend

### Task 3.1: Slow queries and connection lifecycle

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs`
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/config.rs` (threshold default, env-overridable)
- Test: the test module

**Interfaces:**
- Produces: `db.query.slow { elapsed_ms, operation, table: Option<&str> }` at WARN when above `PHOENIX_SLOW_QUERY_MS` (default 1000); `db.connection.retry { attempt, retry_in_ms }` (exists - keep) and `db.connection.recovered { after_attempts }` at INFO.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_slow_query_is_reported_without_its_parameters() {
    let events = capture(|| block_on(db.query_with("SELECT * FROM bot WHERE secret = $value;", params)));
    let slow = events.iter().find(|e| e.message.contains("slow")).unwrap();
    assert!(slow.fields.contains_key("elapsed_ms"));
    assert!(!slow.fields.values().any(|v| v.contains("secret-value")));
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL - no slow-query event.
- [ ] **Step 3: Implement**
Time `Db::query` call sites through one helper; log a statement *summary* (verb + first table) and never the bound parameters.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/platform/storage/phoenix-surreal-engine
git commit -m "feat(db): report slow queries and connection recovery without leaking parameters"
```

### Task 3.2: The SurrealDB server's own output is captured

**Files:**
- Modify: `%APPDATA%\phoenix\service\com.phoenix.store.cmd` (deployment file, not the repo)
- Modify: `crates/hosts/phoenix-cli/src/server/store.rs` (the generator that writes that script)
- Test: `crates/hosts/phoenix-cli/src/server/store.rs`

**Interfaces:**
- Produces: the store task redirects to `%APPDATA%\phoenix\logs\surrealdb.out.log` / `surrealdb.err.log` instead of hiding them with `start /B`.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_store_task_redirects_the_database_output_to_logs() {
    let script = store_task_script(&store_config());
    assert!(script.contains("surrealdb.err.log"));
    assert!(!script.contains("start \"\" /B \""));
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli store_task -j 1`
Expected: FAIL - the script hides the output.
- [ ] **Step 3: Implement**
Emit `start "" /B "<surreal>" ... >> "<logs>\surrealdb.out.log" 2>> "<logs>\surrealdb.err.log"`; keep `Wait-Process`.
- [ ] **Step 4: Run to verify it passes, then re-register the task**
Run: `phoenix service install` (or the store registration path) after the fix so the deployed script changes.
Expected: PASS and the new script on disk.
- [ ] **Step 5: Commit**
```bash
git add crates/hosts/phoenix-cli
git commit -m "fix(store): capture the database server output instead of discarding it"
```

---

## Phase 4: API surface

### Task 4.1: Request completion logging with latency and status

**Files:**
- Modify: `crates/hosts/phoenix-api/src/lib.rs` (middleware)
- Test: the test module

**Interfaces:**
- Produces: `http.request.completed { request_id, method, route, status, latency_ms }`: INFO for 5xx, DEBUG for 4xx, TRACE for 2xx; `/api/live|health|ready` excluded above DEBUG.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_500_is_logged_at_error_with_the_request_id() {
    let events = capture_request("/api/boom", StatusCode::INTERNAL_SERVER_ERROR);
    let event = events.iter().find(|e| e.fields.contains_key("status")).unwrap();
    assert_eq!(event.level, Level::ERROR);
    assert_eq!(event.fields["status"], "500");
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL.
- [ ] **Step 3: Implement**
Latency from the middleware's `Instant`; the route template (not the raw path with ids) as a field.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/hosts/phoenix-api
git commit -m "feat(api): log request completion with latency, status and request id"
```

---

## Phase 5: Agent, model and tools

### Task 5.1: Model call spans

**Files:**
- Modify: `crates/plugins/models/phoenix-models/src/` (the call site that invokes a provider)
- Test: the nearest test module

**Interfaces:**
- Produces: `model.call.start/end { provider, model, latency_ms, tokens_in, tokens_out, cost_micros, attempt, fallback: bool }` - never the prompt or the response text.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_model_call_reports_tokens_and_cost_but_not_the_prompt() {
    let events = capture(|| block_on(call_with_fixture("super secret prompt")));
    let end = events.iter().find(|e| e.message.contains("model.call.end")).unwrap();
    assert!(end.fields.contains_key("tokens_in"));
    assert!(!end.fields.values().any(|v| v.contains("super secret prompt")));
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL.
- [ ] **Step 3: Implement**
Wrap the call in a span with the redacted fields; on error add `error_kind` and the provider status.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/plugins/models/phoenix-models
git commit -m "feat(models): span every model call with tokens, cost and latency"
```

### Task 5.2: Tool call spans and approval outcomes

**Files:**
- Modify: `crates/plugins/tools/phoenix-tools/src/` (dispatch)
- Test: the nearest test module

**Interfaces:**
- Produces: `tool.call { tool, risk, approval, duration_ms, outcome }`; arguments only at DEBUG, truncated to 512 chars and redacted by the existing security redactor.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_denied_tool_call_is_logged_as_denied() {
    let events = capture(|| block_on(dispatch_denied("fs_write")));
    assert!(events.iter().any(|e| e.fields.get("approval").map(String::as_str) == Some("denied")));
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL.
- [ ] **Step 3: Implement**
Use `phoenix_security` redaction for any argument text.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/plugins/tools/phoenix-tools
git commit -m "feat(tools): log tool calls with risk, approval and outcome"
```

---

## Phase 6: Plugins and MCP

### Task 6.1: Plugin lifecycle logging

**Files:**
- Modify: `crates/kernel/phoenix-plugins/src/composition.rs` (activation loop)
- Test: the test module

**Interfaces:**
- Produces: `plugin.activate.start/finish { plugin, duration_ms, outcome }`; `plugin.failed { plugin, error }` at ERROR with the cause; a mount summary `plugin.routes.mounted { count }`.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn a_failing_plugin_names_itself_and_its_cause() {
    let events = capture(|| activate(&failing_plugin()));
    let failed = events.iter().find(|e| e.level == Level::ERROR).unwrap();
    assert_eq!(failed.fields["plugin"], "phoenix.test.failing");
    assert!(failed.fields["error"].contains("boom"));
}
```
- [ ] **Step 2: Run it to verify it fails**
Expected: FAIL.
- [ ] **Step 3: Implement**
Per-plugin span around activation; the summary after the loop.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/kernel/phoenix-plugins
git commit -m "feat(plugins): log activation, failure cause and route mounts per plugin"
```

---

## Phase 7: Frontend and UI debugging

### Task 7.1: Browser error capture and a debug panel

**Files:**
- Create: `frontend/src/lib/debug-log.ts`
- Modify: `frontend/src/main.tsx` (install the global handlers)
- Create: `frontend/src/components/DebugPanel.tsx`
- Test: `frontend/tests/unit/debug-log.test.mjs`

**Interfaces:**
- Produces:
```ts
export const debugLog: {
  info(message: string, data?: unknown): void;
  warn(...): void; error(...): void;
  recent(limit?: number): DebugEntry[];
  subscribe(listener: (entry: DebugEntry) => void): () => void;
};
```
with `window.onerror` and `unhandledrejection` captured, a 200-entry ring buffer, and no prompt or token content.

- [ ] **Step 1: Write the failing test**
```js
test("an unhandled rejection is recorded and capped", () => {
  for (let i = 0; i < 250; i++) debugLog.error(`e${i}`);
  assert.equal(debugLog.recent(1000).length, 200);
  assert.equal(debugLog.recent(1)[0].message, "e249");
});
```
- [ ] **Step 2: Run it to verify it fails**
Run: `bun --cwd frontend run test` (or `node --test frontend/tests/unit/debug-log.test.mjs`).
Expected: FAIL - module does not exist.
- [ ] **Step 3: Implement**
Also log every API failure with method, status, request id from the error envelope, and URL path (no query with secrets).
- [ ] **Step 4: Run to verify it passes**
Expected: PASS; whole frontend suite still green.
- [ ] **Step 5: Commit**
```bash
git add frontend/src frontend/tests
git commit -m "feat(ui): capture browser errors and expose a bounded debug log"
```

---

## Phase 8: Diagnostics surfaces, bounds and final gates

### Task 8.1: One diagnostic bundle for bug reports

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/ops/doctor.rs` (verbose mode) and the existing logs command
- Create: `crates/hosts/phoenix-cli/src/ops/diagnose.rs`
- Modify: `crates/hosts/phoenix-cli/src/cli.rs` (`phoenix diagnose [--out DIR]`)

**Interfaces:**
- Produces: a directory containing `versions.txt`, `service-status.txt`, `models-status.txt`, `doctor.txt`, the last N KB of each log, and `README.txt` explaining what is included.
- Explicitly excluded: `.env`, `phoenix.toml`, `operator.toml`, store password, database dump, prompts.

- [ ] **Step 1: Write the failing test**
```rust
#[test]
fn the_diagnostic_bundle_never_contains_env_or_operator_files() {
    let dir = bundle_for_test().unwrap();
    let names = list_files(&dir);
    assert!(!names.iter().any(|n| n.contains(".env") || n.contains("operator.toml") || n.contains("phoenix.toml")));
    assert!(names.iter().any(|n| n.contains("versions.txt")));
}
```
- [ ] **Step 2: Run it to verify it fails**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli diagnose -j 1`
Expected: FAIL - command missing.
- [ ] **Step 3: Implement**
Reuse the existing log locations (`PHOENIX_HOME/logs`) and `ServiceReport`.
- [ ] **Step 4: Run to verify it passes**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/hosts/phoenix-cli
git commit -m "feat(cli): add a redacted diagnostic bundle for bug reports"
```

### Task 8.2: Volume budget and redaction canary

**Files:**
- Create: `crates/hosts/phoenix-cli/tests/log_budget.rs`
- Create: `crates/hosts/phoenix-cli/tests/log_redaction.rs`

- [ ] **Step 1: Write the failing tests**
```rust
#[test]
fn one_startup_stays_within_the_log_budget() {
    let bytes = run_startup_capture().len();
    assert!(bytes < 2 * 1024 * 1024, "startup produced {bytes} bytes");
}

#[test]
fn a_canary_secret_never_reaches_the_log() {
    std::env::set_var("OPENROUTER_API_KEY", "sk-canary-do-not-log-1234567890");
    let output = run_capture(&["models", "list"]);
    assert!(!output.contains("sk-canary"));
}
```
- [ ] **Step 2: Run them to verify the current behavior**
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli --test log_budget --test log_redaction -j 1`
Expected: PASS or the measured number recorded; a FAIL is the bug to fix before any logging is added elsewhere.
- [ ] **Step 3: Fix whatever they expose** (level downgrade, dedupe, or redaction).
- [ ] **Step 4: Run to verify they pass**
Expected: PASS.
- [ ] **Step 5: Commit**
```bash
git add crates/hosts/phoenix-cli/tests
git commit -m "test(cli): bound startup log volume and prove secrets never reach the log"
```

### Task 8.3: Final gates

- [ ] **Step 1:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check --workspace -j 1` → PASS.
- [ ] **Step 2:** `cargo test -p phoenix-observability -p phoenix-core -p phoenix-api -p phoenix-supervisor -j 1` → PASS.
- [ ] **Step 3:** `bun --cwd frontend run verify` → PASS.
- [ ] **Step 4:** Restart the service and confirm one startup's logs contain every phase with `outcome=ok`, no repeated warning storm, and a ready endpoint.
- [ ] **Step 5:** Commit the final doc update (`docs/observability/README.md` pointing at the schema, level matrix and diagnostic bundle).

## Execution notes

- Phases 1-2 and 5-6 share `serve.rs` and the API crate: run them one cargo command at a time on this host.
- Every task that writes a field must also write the assertion that the field never holds a secret.
- `tokio-console` remains an opt-in feature for async deadlock debugging: document `cargo run --features tokio-console -- serve` and `tokio-console` in the schema doc (Task 0.1).
