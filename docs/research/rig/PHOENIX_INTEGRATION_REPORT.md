# Phoenix Integration Report

Date: 2026-10-20/21
Baseline commit: `a7df9f1`; `HEAD` moved to `74af406` during the work (the merge was applied
on top of these uncommitted changes, and every change below was re-verified to be present
afterwards).
Working tree: uncommitted implementation changes plus pre-existing user changes.

This report describes what was integrated, what changed at the public boundary, and what was
deliberately left alone. Test evidence is in `PHOENIX_TEST_REPORT.md`.

## 1. Integration summary

The work extends Phoenix's existing model and agent layers. It does not add a crate, a
provider, a database migration or a background process.

| Area | Integration |
| --- | --- |
| Core contracts | `FallbackMode` on `ModelDescriptor`; `UnsupportedCapability` error |
| Configuration | Retry, fallback and agent-bound fields with defaults and validation |
| Model layer | Capability preflight, retry policy, explicit fallback, `RouterTrace`, awaited usage |
| Agent layer | Honored step limit, per-request timeout, tool-error ceiling, middleware, route events |
| API | `UnsupportedCapability` maps to HTTP 400 |
| CLI | No new flags; behavior follows configuration |
| Storage | No schema change; route trace is an existing `run_events` row |
| Providers | No adapter changes; all existing adapters benefit |

## 2. File-by-file changes

### 2.1 `phoenix-core`

- `src/model.rs`: added `FallbackMode` and the serde-defaulted
  `ModelDescriptor.fallback_mode`.
- `src/error.rs`: added `UnsupportedCapability` and its `ErrorClass::Validation` mapping.
- `src/failure.rs`: maps `UnsupportedCapability` to `NodeFailureClass::InvalidInput`.
- `src/lib.rs`: re-exports `FallbackMode`.

These are additive. Older serialized descriptors load with `FallbackMode::Disabled`; older
match statements that use `_` continue to compile.

### 2.2 `phoenix-config`

- `ProviderConfig`: `retry_base_delay_ms`, `retry_max_delay_ms`, `retry_jitter`.
- `ModelConfig`: `fallback_mode: Option<FallbackMode>`.
- `AgentConfig`: `request_timeout_seconds`, `max_consecutive_tool_errors`,
  `strict_capabilities`.
- Defaults: 250 ms, 30 s, jitter on; fallback mode unset; 120 s timeout; 3 tool errors;
  strict off.
- Validation: delay bounds, max >= base, max retries <= 12, fallback mode/list consistency,
  known non-self fallback ids, max steps 1..=100, timeout 1..=3600, tool-error ceiling <= 20.

All fields have defaults; an existing TOML file loads unchanged. Invalid values are reported
with a path such as `agent.max_steps` rather than a generic failure.

### 2.3 `phoenix-models`

- `src/retry.rs` (new): `RetryPolicy`, attempt counting, exponential delay, jitter,
  `retry-after` precedence.
- `src/capabilities.rs` (new): `CapabilityNeed`, `CapabilityIssue`, `CapabilityReport`,
  `inspect`, `enforce`.
- `src/structured.rs` (new): JSON-schema format/request helpers and typed parsing.
- `src/router.rs`:
  - capability enforcement before completion and stream dispatch;
  - retry loop driven by `RetryPolicy`;
  - circuit-breaker updates by error class;
  - awaited usage sink on success/failure;
  - explicit `FallbackMode::Configured` fallback;
  - `RouterTrace`, `RouterAttempt`, `complete_traced`, `stream_traced`;
  - disabled providers excluded at build time.
- `src/registry.rs`: infers `FallbackMode` from the legacy `fallbacks` list.
- `src/lib.rs`: exports the new modules and types.

`ChatResponse` was intentionally not changed. Existing callers of `complete`, `complete_with`,
`stream` and `stream_with` keep their signatures.

### 2.4 `phoenix-agent`

- `src/middleware.rs` (new): `AgentMiddleware`, `MiddlewareStack`, `MiddlewareContext`,
  `ToolGate`. Every callback runs inside `catch_unwind`, and the tool set of a model request
  is restored if a middleware changes it, so a broken or overreaching observer can neither
  abort a run nor smuggle a tool past the registry.
- `src/lib.rs`:
  - `middleware` field and `with_middleware`/`with_agent_middleware`;
  - model-request/response callbacks in the turn loop;
  - tool-call gate before dispatch and tool-result callback after resolution;
  - `max_steps` from validated configuration (defensive 1..=100 clamp);
  - per-request deadline for streaming and non-streaming calls;
  - consecutive tool-error counter with reset on success;
  - `observe_route` emits a `model.routing` event for retries/fallbacks;
  - route trace is obtained through `complete_traced`/`stream_traced`.

The loop still persists the failing tool result before returning the tool-error ceiling
failure. Cancellation and approval semantics are unchanged.

### 2.5 `phoenix-api`

- `phoenix_error` maps `UnsupportedCapability` to HTTP 400 alongside `Invalid`.
- `tests/evolution.rs` adds `..Default::default()` to two config struct literals so the new
  fields do not break the test fixture.

No route, response shape or SSE event contract changed. The route trace is an event kind
inside the existing event stream, not a new endpoint.

### 2.6 Examples and notices

- `phoenix.toml.example`: documented retry knobs, fallback mode, request timeout,
  consecutive tool errors and strict capabilities.
- `THIRD_PARTY_NOTICES.md`: added a Rig research-only attribution section.
- `docs/PHOENIX_ARCHITECTURE.md`: added a runtime section describing capability checks,
  retries, fallback, execution bounds, middleware and structured output.
- `docs/research/rig/`: the eight required documents.

## 3. Behavior changes visible to users

| Change | Impact | Mitigation |
| --- | --- | --- |
| `agent.max_steps` above 8 is honored | Longer runs for configurations that set e.g. 60 | This is the intended fix; budgets still apply |
| Fallback switches are now logged and emitted as events | New `model.routing` event on degraded routing | Additive event kind; existing consumers ignore unknown kinds |
| Capability preflight can refuse a request | A request using an explicitly unsupported feature fails before the provider | Clear typed error; strict mode opt-in |
| Retry delay is configurable | Existing `max_retries` still works; defaults add delay/jitter | Set `max_retries = 0` to disable retries |
| Per-request timeout adds a failure mode | A stalled request now fails instead of hanging | Default 120 s; configurable 1..=3600 |
| Tool-error ceiling stops a run | A repeated failing loop fails with `Tool` | Default 3; set 0 to disable |

No silent fallback was introduced. A request is served by the requested model unless the
operator explicitly configured a fallback and the mode permits it.

## 4. Integration with existing subsystems

### 4.1 Router callers

All existing router callers continue to use the compatibility methods. The agent additionally
uses the traced variants so retries/fallbacks become run events. The CLI and API obtain the
router through the existing builder; they do not need new wiring.

### 4.2 Observability

`model.routing` events carry:

```json
{
  "requested_model": "...",
  "served_model": "...",
  "fallback_used": true,
  "attempts": [
    {
      "model_id": "...",
      "provider": "...",
      "attempt": 1,
      "ok": false,
      "error": "public message",
      "retry_after_ms": 250,
      "fallback": false
    }
  ]
}
```

The payload is the serialized `RouterTrace`. It contains no headers, URLs or credentials.
`RouterAttempt.error` is the public error message.

### 4.3 Budgets and usage

The usage sink is awaited inside the router before returning. This fixes a class of lost
accounting where a detached sink could miss a failed or fallback attempt. The agent's existing
budget hierarchy still records steps, tool calls and usage; the router does not bypass it.

### 4.4 Approvals and policy

Middleware runs before `resolve_tool_call`, but a denied call is converted to a normal
`ToolCallResult::Denied` outcome. It never reaches the tool registry, so approvals and policy
cannot be bypassed. An allowed call still goes through approval parking, auto-review and the
registry's decision. The denial is written to the transcript (so the model learns why the call
was refused) and recorded as a `tool.denied` run event.

### 4.5 Event stream and API

The `model.routing` event is persisted in `run_events` and therefore appears in the existing
cursor-based replay endpoint. No new API route was added. The SSE contract for text deltas,
tool calls and turn diffs is unchanged.

## 5. Preserved user work

The following files were modified in the working tree by the user before or during this work
and were left untouched by the integration:

- `crates/phoenix-storage/src/store.rs`
- `crates/platform/security/phoenix-security/src/path.rs`
- `crates/plugins/tools/phoenix-tools/src/lib.rs`
- `crates/plugins/tools/phoenix-unified-exec/Cargo.toml`
- `crates/plugins/tools/phoenix-unified-exec/src/lib.rs`
- `crates/plugins/tools/phoenix-unified-exec/src/capture.rs` (new, user)
- `crates/plugins/tools/phoenix-unified-exec/src/process.rs` (new, user)
- `docs/IRONCLAW_FEATURE_PLAN.md` (new, user)

The transient `phoenix-unified-exec` compile error observed during the run was resolved by the
user's concurrent edit, not by this work.

The only edit made to a user-owned file was a one-line import of
`cap_fs_ext::OpenOptionsSyncExt` in `crates/platform/security/phoenix-security/src/fs_ops.rs`. That file is new
user work and uses `OpenOptions::nonblock`, which requires the extension trait to be in scope.
The import changes no behavior; it only restores compilation. It was added after the user's
concurrent edit removed it, and the final workspace check passed with it in place.

## 6. Verification

Executed on this host:

```text
cargo check --workspace --all-targets          # passed
cargo test -p phoenix-models --lib             # 36 passed
cargo test -p phoenix-config --lib             # 23 passed
cargo test -p phoenix-agent --lib              # 62 passed
cargo test -p phoenix-orchestrator --lib       # 48 passed
cargo test -p phoenix-tools --lib              # 79 passed
cargo test -p phoenix-api --test evolution     # 12 passed
cargo test -p phoenix-core --doc               # passed
cargo test -p phoenix-models --doc             # passed
cargo test -p phoenix-agent --doc              # passed
```

Another merge, started in this working tree by other work, left conflict markers in
`README.md`, `docs/FEATURE_PARITY_MATRIX.md` and `crates/hosts/phoenix-cli/src/setup.rs`; the last
one broke the build. The conflicts were resolved (keeping both sides' accurate content) and
the workspace check passes with no exclusions. The same merge also brought two routers that
both claimed `GET /api/memory/health`; the agent-memory handler keeps the path the
documents describe and the engines' narrower report moved to
`/api/memory/extraction/health`. The baseline doctest failure
(`extern location for phoenix_core does not exist`) was a build-directory state problem and
no longer occurs.

Live provider tests, audio/video paths and OS-sandbox integration tests were not executed
because the credentials/hardware are not available here. Two `phoenix-tools` tests failed in
one run under heavy concurrent build load and passed on rerun; the details are in
`PHOENIX_TEST_REPORT.md`, section 10.1. See that report for logs and caveats.

## 7. Rollback

The work is uncommitted on top of `a7df9f1`. A rollback is a checkout of the files listed in
section 2, with the caveat that `Cargo.lock` also contains user changes for
`phoenix-unified-exec` and must not be reverted wholesale. There are no database migrations or
background jobs to undo.
