# Observability

## Overview and purpose

Phoenix emits structured logs, spans, metrics and an event fan-out for the
runtime, API and supervised service. The implementation lives in
`crates/platform/observability/phoenix-observability` and is consumed by every
crate through `tracing`.

## Responsibilities

- Initialize `tracing`/`tracing-subscriber` (compact or JSON, env filter).
- Export OTLP traces/metrics when configured (collector port from `config/endpoints.json`, `otlp`).
- Fan out plugin/runtime events.
- Provide request correlation (`x-request-id`) and span context.
- Keep secrets and prompt content out of logs.

## Important pieces

- `phoenix-observability` crate: logging, metrics and event fan-out.
- API correlation middleware (`phoenix-api/src/lib.rs:1652-1753`).
- Plugin event bus (`phoenix-plugin-sdk/src/events.rs`).
- `phoenix-vitals` plugin: resource sampling for the always-on service.
- `phoenix-journal` plugin: agent work journal, task receipts, audit log.
- Event schema and level policy: `docs/observability/event-schema.md` and
  `docs/observability/level-matrix.md`.

## Data flow

```mermaid
flowchart LR
  CODE[tracing spans/events] --> SUB[tracing-subscriber]
  SUB --> LOGS[stdout / rotating server log]
  SUB --> OTLP[OTLP exporter (otlp port from config/endpoints.json)]
  API[x-request-id middleware] --> CODE
  VITALS[phoenix-vitals] --> METRICS[metrics]
  METRICS --> OTLP
  EVENTS[plugin EventBus] --> CONSUMERS[subsystems]
```

## Log level policy

`docs/observability/level-matrix.md` defines when to use ERROR/WARN/INFO/DEBUG/
TRACE. The counts quoted there are not reproducible from the current tree
(355 WARN vs ~403 `warn!` today) and should be regenerated with a stated
method.

## Correlation

Every API request gets an `x-request-id` (header, span field and error
envelope), so a user-visible error can be matched to server logs.

## Privacy

Logs must not contain credentials, tokens, prompts, or sensitive database
contents. Redaction lives in `phoenix-sanitization` and `phoenix-security`.

## Testing

Observability is exercised indirectly through host and runtime tests; there is
no dedicated end-to-end telemetry assertion suite in the workspace.

## Current limitations

- Stale counts in the level matrix.
- Tokio Console requires a separate unstable diagnostics build.
- The plugin event bus has no production consumers yet.

## Related documentation

- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`DATA_FLOW.md`](DATA_FLOW.md)
- [`../../docs/RUST_DEVELOPER_TOOLING.md`](../RUST_DEVELOPER_TOOLING.md)
