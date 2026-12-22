# Streaming correctness core: design

Date: 2026-12-22
Status: approved by direct user instruction ("write a full detailed plan and implement it")
Scope: Option A of the streaming research synthesis.

## Intent and why

Phoenix already streams end to end on the happy path: provider SSE parsers
produce `ChatStream` chunks, the agent turns them into `AgentStreamEvent`s, the
API journals and replays them over SSE, and the TUI/ACP/web clients consume
them. The research across the provider, agent, API and client layers found that
the streamed path is not *trustworthy*: it loses money accounting, can be killed
while healthy, can contradict itself on replay, and can silently claim a
capability the adapter does not have. This workstream fixes those defects
before any new streaming surface (live TUI paint, reasoning deltas, subagent
progress, channel streaming) is added.

## Evidence (verified in this checkout)

1. **Total timeout kills active streams.** `ProviderAdapter::build` applies
   `reqwest::ClientBuilder::timeout` to the whole response
   (`crates/plugins/models/phoenix-models/src/adapters.rs:189-192`, documented
   as covering the streamed response at 70-75). The agent additionally computes
   one fixed deadline before the stream opens and reuses it for every chunk
   (`crates/plugins/agents/phoenix-agent/src/lib.rs:8050-8064, 8085-8090`). The
   legacy provider stack deliberately uses `read_timeout` for streams
   (`crates/plugins/models/phoenix-model-providers/src/providers/api_client.rs:302-306`,
   regression test `streaming_request_survives_beyond_total_timeout` at 925).
2. **Usage and budget accounting is lost when a stream does not end cleanly.**
   The router stream wrapper settles reservations and records `UsageRecord`
   only after the wrapped stream returns `None`
   (`crates/plugins/models/phoenix-models/src/router.rs:940-982`). A consumer
   drop or a mid-stream error leaves `CostReservation::drop` to book the whole
   reserved upper bound as spent-and-indeterminate
   (`crates/kernel/phoenix-core/src/budget.rs:377-392`).
3. **The run-events SSE has no terminal frame.** On a terminal run it breaks
   out of the stream loop without emitting anything
   (`crates/plugins/agents/phoenix-agent/src/runs_surface.rs:283-303, 313-324`),
   so a client cannot distinguish completion from a dropped connection.
4. **Chat SSE reconnect after a completed run yields a spurious error.**
   `pump_journaled_chat_stream` counts the terminal event in `seen` but skips
   it when `seen <= skip` (`crates/hosts/phoenix-api/src/lib.rs:7056-7064`).
   On reconnect after the terminal was already delivered, the pump returns
   without sending a terminal event and `terminal_event_stream` synthesizes
   "the run stream ended without a terminal event" (`lib.rs:6698-6704`).
5. **The streaming capability gate is never exercised.** The agent's stream
   path never sets `ChatRequest.stream`
   (`crates/plugins/agents/phoenix-agent/src/lib.rs:7940-7941`), while
   `capabilities::enforce` checks streaming only when it is true
   (`crates/plugins/models/phoenix-models/src/capabilities.rs:131-135`). A
   model whose adapter declares streaming `Unsupported` (Gemini,
   `adapters.rs:97-102`) is still routed into `stream()`.

## Goals

- A streamed model response is bounded by provider *silence*, not by total
  wall-clock time, on both the HTTP transport and the agent loop.
- A stream that ends by error, cancellation, or consumer drop settles its
  budget reservation from the last observed usage and records what it can.
- The run-events SSE always ends with an explicit terminal frame on a terminal
  run.
- Reconnecting to the chat SSE after a completed run ends cleanly with the
  terminal event instead of a synthetic error.
- A request that goes through the streaming path is capability-checked as a
  streaming request.

## Non-goals

- TUI incremental painting, ACP cancellation, reasoning-delta events,
  subagent progress streaming, bot/channel streaming, voice streaming.
- Implementing Gemini streaming or an OpenAI-compatible streaming endpoint.
- Group-room SSE replay cursors.
- Reworking the three coexisting provider stacks.
- Any new operator-facing `streaming = on|off|auto` configuration (a later
  workstream; this design only makes the existing choice honest).

## Anti-goals

- Making a buffered provider look streamed, or displaying buffered text as
  verified streaming.
- Weakening the existing terminal-event guarantees, tests, or timeouts.
- Changing the meaning of `agent.request_timeout_seconds` for non-streaming
  requests.
- Hiding a provider or accounting failure.

## Constraints

- External SurrealDB only; no embedded storage.
- No new dependencies, no lint suppression, no `unwrap`/`expect` in
  production paths, no test weakening.
- Preserve the user's uncommitted work in the tree; only touch files this
  workstream owns.
- All feature configurations touched must still compile.

## Approaches considered

- **A. Streaming correctness core (chosen).** Fix the five defects above
  across provider, agent and API. Highest blast radius, no new surfaces, and
  every later streaming feature depends on it.
- **B. Live experience.** TUI paint, ACP cancel, reasoning deltas, subagent
  progress. Valuable but builds on top of the defects in A.
- **C. Full streaming option.** A plus a typed on/off/auto config, Gemini
  buffered fallback and channel streaming. Several independent projects; too
  wide for one reviewed increment.

The user chose A by approving the recommendation and asking for a full plan
plus implementation.

## Detailed design

### A1. Stream-aware timeouts

**Transport.** `ProviderAdapter` keeps one `reqwest::Client`, but it is built
with `read_timeout(request_timeout)` (idle between reads) plus the existing
bounded connect timeout, instead of a total `timeout`. `AdapterInner` stores
the configured `request_timeout`; `exchange` (the buffered request helper)
applies it per request with `RequestBuilder::timeout`, so buffered calls keep
exactly today's total deadline. Streaming request builders get no per-request
timeout and therefore inherit the idle read timeout. This mirrors the legacy
`ApiClient` design.

**Agent loop.** The deadline that bounds *opening* the stream stays a fixed
deadline. Inside the chunk loop the timeout branch is re-armed on every
iteration (`tokio::time::sleep` created inside the loop), so it bounds the gap
between chunks. Cancellation and event-channel closure keep racing every
iteration. The error message names the setting and says no chunk arrived.

**Tests.**
- `phoenix-models`: a chunked local HTTP server sends a data line every gap;
  with `timeout_ms` shorter than the total stream duration, `stream()` still
  yields every chunk (regression: total-timeout kill).
- `phoenix-models`: the same server stalls longer than the timeout; the
  stream errors (idle bound still enforced).
- `phoenix-agent`: a provider that emits a chunk every ~300 ms for ~1.5 s with
  `request_timeout_seconds = 1` completes (old code timed out); the existing
  never-yields test still times out.

### A2. Stream accounting on error and drop

`open_stream` wraps the provider stream in a generator that owns a
`StreamAccounting` guard:

```rust
struct StreamAccounting {
    reservations: Vec<CostReservation>,
    last_usage: Option<Usage>,
    sink: Option<Arc<dyn UsageSink>>,
    provider: String,
    upstream_model: String,
    run_id: Option<String>,
    metrics: Option<Arc<Metrics>>,
    finished: bool,
}
```

- `observe(usage)` stores the last usage chunk.
- `finish_ok()` settles reservations with the final usage, records
  `UsageRecord { ok: true }`, increments metrics, marks finished.
- `fail(error_kind)` settles with `last_usage` when present, records
  `UsageRecord { ok: false, error_kind }`, marks finished.
- `Drop` runs only when not finished (consumer cancelled or dropped): it
  settles every reservation from `last_usage` when one was observed (so the
  budget is charged the measured cost, not the upper bound), then, if a usage
  existed and a Tokio handle and sink are available, spawns the usage record
  write with `ok: false, error_kind: "stream_dropped"`; a write failure is
  logged, never silently discarded. With no observed usage the reservations
  keep today's indeterminate upper-bound behavior.

A mid-stream `Err` item is accounted with `fail` before it is yielded; the
provider error stays the item the caller sees. A sink failure at the normal
end is still yielded as an error after the content, as today.

**Tests.** Router stream tests: a stream that yields usage then errors leaves
the budget charged the measured cost and records one failed usage; a stream
that yields usage then is dropped does the same; a stream dropped before any
usage keeps the existing indeterminate reservation test.

### A3. Terminal frame for the run-events SSE

Before breaking on an observed terminal run state, the stream yields one
named `end` event carrying `run_id`, `state`, and `last_seq`. The two
terminal-state branches (caught-up and idle) share one helper so they cannot
diverge. Deadline and repository-error paths keep their `error` frames.

**Tests.** In `runs_surface`: a completed run with events ends with
`event: end` after the last event and carries its state/sequence; an empty
completed run still yields the `end` frame; the deadline test still sees only
the error frame.

### A4. Chat SSE resume after a completed run

In `pump_journaled_chat_stream`, terminal events are detected *before* the
`skip` filter. A reconnect whose cursor already covers the terminal row
re-delivers that terminal event (new SSE id, same payload) so
`terminal_event_stream` completes normally instead of synthesizing an error.
Non-terminal events keep the exact current skip behavior.

**Tests.** In `phoenix-api`: extend the admitted SSE test (or add a sibling)
to reconnect with the id of the *last* event: the second body must end with
the completed terminal event and must not contain the synthesized
"ended without a terminal event" error.

### A5. Streaming capability enforcement

The agent sets `request.stream = true` immediately before the streaming
provider call (the buffered branch leaves it false). `capabilities::enforce`
then requires `CapabilityNeed::Streaming`, so an adapter-declared
`Unsupported` streaming model is refused with `UnsupportedCapability` before
dispatch, and `NotVerified` warns by default and fails strict mode.

**Tests.**
- `capabilities`: `request.stream = true` with streaming `Unsupported` is an
  error; with `NotVerified` it warns by default and errors strict.
- `phoenix-models` router: a streaming request to a model whose capability is
  `Unsupported` is refused before the provider's `stream` is called.
- `phoenix-agent`: existing stream tests keep passing with the flag set.

## Risks

- Setting `request.stream` may surface `NotVerified` streaming warnings for
  models that stream fine today. That is honest capability reporting; strict
  mode is where it becomes an error.
- Per-chunk idle timeout changes behavior for streams that intentionally
  pause > timeout between chunks (e.g. long tool-free reasoning). The setting
  is operator-controlled and the error names it.
- Drop-time usage recording is best-effort by nature (no async context in
  `Drop`); the budget settlement is synchronous and always happens.
- `read_timeout` changes the transport bound for all requests; buffered calls
  get their total timeout back explicitly in `exchange`, which is the only
  buffered HTTP helper in the adapter.

## What is left to the builder

- Exact test fixtures for the chunked HTTP server (mirror
  `api_client.rs::spawn_chunked_server`).
- Whether the agent's idle timeout should also bound the time spent blocked on
  the consumer channel; this design counts it as inactivity, matching the
  previous fixed-deadline behavior.
- Running the DB-backed `phoenix-api` tests requires the isolated external
  SurrealDB service; if it is unavailable the case is recorded as unrun.
