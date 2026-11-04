# Rig Feature Audit and Phoenix Decisions

This audit compares Rig `0.45.0` (`a9b6ff9`) with Phoenix at commit `a7df9f1` and records the
disposition of each feature. "Adopt" means implement the same capability natively in Phoenix;
it never means adding Rig as a dependency or copying source.

## 1. Summary table

| # | Capability | Rig | Phoenix baseline | Decision |
| --- | --- | --- | --- | --- |
| 1 | Normalized completion request | `rig-core/completion` | `phoenix-models::ChatRequest` | Keep Phoenix design; no change |
| 2 | Provider adapters | Many provider modules and protocol crates | OpenAI-compatible, Anthropic, Gemini, Ollama, etc. | Keep curated set; no new providers |
| 3 | Streaming | `rig-core/streaming`, `rig-agent/agent/streaming` | `ChatStream`, SSE turn path | Keep; add timeout and route tracing |
| 4 | Tool calling / typed tools | `rig-agent/tool`, `rig_tool` derive | `ToolRegistry`, `ToolSpec`, plugin tools | Keep; no macro dependency |
| 5 | Agent builder/runner | `rig-agent/agent/builder.rs`, `runner.rs` | `AgentRunner` + loop | Keep loop; extract small modules |
| 6 | Agent hooks | `DispatchAction`, `OutcomeAction`, invalid-tool hook | External `phoenix-hooks` commands | Add native in-process middleware; keep external hooks |
| 7 | Capability catalog | `rig-core/catalog` + `models.json` | `ModelDescriptor` + tri-state `Capabilities` | **Adopt**: enforce before dispatch |
| 8 | Context/output limits | Catalog facts and option validation | Descriptor fields, unused for enforcement | **Adopt**: context/output checks |
| 9 | Retry/backoff | Error retryability + provider retry | `max_retries`, no policy/config | **Adopt**: bounded policy + jitter + `retry-after` |
| 10 | Model fallback | Configurable via provider/agent composition | Implicit non-empty `fallbacks` | **Adopt**: explicit mode, trace, event |
| 11 | Structured output | Output-tool contract, reprompts, extractor | `ResponseFormat::JsonSchema`, no parser | **Adopt**: format + parse helpers |
| 12 | Embeddings | `rig-core/embeddings` + stores | `ChatProvider::embeddings` | Keep, do not expand |
| 13 | Vector stores / RAG | ~15 store crates | `phoenix-memory` + SQLite | Defer |
| 14 | Image generation | `image_generation` | `phoenix-models/images.rs` | Keep |
| 15 | Audio generation | `audio_generation` | None | Defer |
| 16 | Transcription | `transcription` | None | Defer |
| 17 | Rerank | `rerank.rs` | None | Defer |
| 18 | MCP | `rig-rmcp` | `phoenix-mcp` | Keep Phoenix implementation |
| 19 | Harness/evaluation protocol | `rig-harness`, `rig-harness-protocol` | `phoenix-evolution` | Keep Phoenix implementation |
| 20 | Observability/telemetry | `observe`, `telemetry` | `phoenix-observability`, events | Keep; add route trace event |
| 21 | Secret redaction | `rig-core/redact.rs` | `phoenix-security::redact` | Keep |
| 22 | Cancellation | Run-level cancellation | `CancellationToken` + stream drop | Keep |
| 23 | Multi-agent | Agent composition, integrations | `phoenix-orchestrator`, delegation tools | Keep |
| 24 | Sandbox/process containment | Not a primary Rig concern | `phoenix-sandbox`, unified exec, approvals | Keep, no change |
| 25 | MSRV / edition | 2024 / 1.97.1 | 2021 / 1.82 | Do not adopt Rig dependency |

## 2. Adopted capabilities (implemented natively)

### 2.1 Capability negotiation

Rig resolves a model's facts from a catalog and rejects unsupported generation options.
Phoenix already had a `Capabilities` struct with `Supported`, `Unsupported`, `Unknown` and
`NotVerified`, but the router did not consult it.

Native implementation:

- `phoenix-models/src/capabilities.rs` inspects a `ChatRequest` and derives the capabilities
  it needs: text input/output, streaming, tool calling, structured output, image input and
  file input.
- Context-window and output-limit checks use the descriptor and a conservative token
  estimate.
- `Unsupported` is always an error (`PhoenixError::UnsupportedCapability`).
- `NotVerified` is a warning in the default permissive mode and an error when
  `agent.strict_capabilities = true`.
- The router enforces the report before calling a provider; it never silently strips a
  feature or guesses support from a model name.

Why not copy Rig's catalog: Phoenix's descriptor is smaller, already populated by its
configuration, and does not need a generated multi-provider fact table. The behavioral
contract is what matters.

### 2.2 Retry and backoff

Rig models retryability and `retry-after` in its error layer. Phoenix had a fixed retry loop
and a provider `max_retries` value.

Native implementation (`phoenix-models/src/retry.rs`):

- `RetryPolicy { max_attempts, base_delay, max_delay, jitter }`.
- Exponential delay capped at `retry_max_delay_ms`, with full jitter in `[half, full]`.
- A provider `retry-after` hint wins over the computed delay and is clamped to the maximum.
- Only errors classified as retryable are retried; client errors are not.
- Every attempt is recorded in `RouterTrace` with the applied delay.

Configuration (`ProviderConfig`): `retry_base_delay_ms`, `retry_max_delay_ms`,
`retry_jitter`. Validation bounds the values.

### 2.3 Explicit, observable fallback

Rig composes providers/models; Phoenix had an implicit rule that any non-empty `fallbacks`
list enabled fallback, with no trace.

Native implementation:

- `FallbackMode::{Disabled, Configured}` on `ModelDescriptor`.
- `ModelDescriptor.fallback_mode` is serialized; when unset, non-empty `fallbacks` infers
  `Configured` to preserve historical configuration.
- `ModelRouter` consults fallbacks only when the mode is `Configured`.
- Only the operator-authored fallback ids are tried, in order. Phoenix never selects another
  provider or model on its own.
- Each attempt, including the fallback flag and error, is recorded in `RouterTrace`.
- `complete_traced` and `stream_traced` expose the trace. The agent writes a `model.routing`
  run event when a fallback was used or more than one attempt was needed.
- A fallback switch is logged at `warn` with the requested and served model.

### 2.4 Configurable agent execution limits

Rig's agent runner has explicit run policy and stop conditions. Phoenix had a hard-coded
`clamp(1, 8)` in the loop even though `agent.max_steps` defaulted to 60.

Native implementation:

- `agent.max_steps` is validated to `1..=100` and used directly (with a defensive clamp in
  the loop for hand-built configs).
- `agent.request_timeout_seconds` (1..=3600) bounds a whole model request, including a
  streamed response, with `PhoenixError::Timeout`.
- `agent.max_consecutive_tool_errors` (0..=20) stops a run that keeps receiving failing tool
  results. A successful result resets the counter; `0` disables the guard.
- The step-limit failure remains `BudgetExhausted` so existing API/state handling is
  unchanged.

### 2.5 Native middleware

Rig hooks can observe, rewrite or skip a tool call. Phoenix's external command hooks are
useful for operator policy but cannot cheaply observe in-process state.

Native implementation (`phoenix-agent/src/middleware.rs`):

- `AgentMiddleware` callbacks: `on_model_request`, `on_model_response`, `on_tool_call`,
  `on_tool_result`.
- `MiddlewareStack` preserves insertion order. The first tool denial wins.
- `on_model_request` may adjust the request; `on_tool_call` returns `ToolGate::Allow` or
  `ToolGate::Deny(reason)`.
- The tool set is protected: a middleware that adds or removes a tool has the original set
  restored and is reported.
- Every callback runs inside `catch_unwind`, so a panicking middleware cannot abort a run.
- Middleware cannot widen permissions: a denied call is reported to the model as a denial and
  is never dispatched. The tool registry's policy and approvals still apply to allowed calls.
- Installed with `AgentRunner::with_middleware` or `with_agent_middleware`.
- Callbacks are synchronous and infallible so a broken observer cannot abort a run.

Rig's rewrite/skip actions were deliberately not copied. Phoenix's policy layer already
decides whether a call is allowed; a second mutation surface would make audit semantics
ambiguous.

### 2.6 Structured-output helpers

Rig has an output-tool contract with reprompts. Phoenix already had
`ResponseFormat::JsonSchema` and adapter support, but no typed parsing helper.

Native implementation (`phoenix-models/src/structured.rs`):

- `json_schema_format(name, schema)` builds `ResponseFormat::JsonSchema`.
- `with_json_schema(request, name, schema)` sets it on a request.
- `extract_json_text` removes one Markdown fence (with or without a language tag) but does not
  repair invalid JSON.
- `parse_structured::<T>` maps a contract violation to `PhoenixError::Invalid`.
- `parse_structured_response` works on a normalized `ChatResponse`.

The output-tool/reprompt design was not adopted because Phoenix's agent loop already supports
tool calls and a typed parser is sufficient for callers that use JSON-schema response formats.

## 3. Deferred capabilities

These are real Rig capabilities that Phoenix did not need for this milestone. They are
recorded so a future decision is deliberate rather than accidental.

| Capability | Why deferred |
| --- | --- |
| Vector-store adapters (LanceDB, Qdrant, Postgres, etc.) | Phoenix's memory is SQLite-backed and product-specific. A trait plus 15 adapters would be a separate project. |
| Embedding model abstraction | `ChatProvider::embeddings` already exists; no product requirement for a second abstraction. |
| Audio generation and transcription | No Phoenix surface or configured provider for these modalities. |
| Rerank | No retrieval pipeline that would consume it. |
| `rig_tool` derive macro | Phoenix tool specs are dynamic and policy-driven; a proc-macro dependency would not simplify that. |
| Harness protocol / ECS | Phoenix has its own evolution and orchestration layers. |
| Provider catalog (`models.json`) | Phoenix configuration is operator-authored; importing a generated catalog would create a second source of truth. |
| Provider breadth (Bedrock, Vertex, gRPC Gemini, etc.) | Phoenix supports the providers its product exposes. Adding a provider is independent of this work. |

## 4. Rejected approaches

1. **Add `rig` or `rig-core` as a dependency.** Rejected: MSRV/edition mismatch, dependency
   graph size, duplicated routing/agent/tool responsibilities and two sources of truth.
2. **Thin wrapper around Rig agents.** Rejected: would bypass Phoenix's approvals, policy,
   audit, budgets, persistence and event stream.
3. **Copy Rig source files.** Rejected: not needed for the adopted behaviors, and it would
   create a maintenance and license-obligation burden disproportionate to the benefit.
4. **Silent fallback.** Rejected: every switch must be configured, logged and observable.
5. **Guess capabilities from model names.** Rejected: the descriptor is the contract; unknown
   is not support.
6. **Unbounded retries or steps.** Rejected: all loops are bounded by configuration and
   validation.

## 5. Traceability

| Decision | Phoenix files | Tests |
| --- | --- | --- |
| Capability negotiation | `crates/plugins/models/phoenix-models/src/capabilities.rs`, `router.rs` | `phoenix-models` capability/router tests |
| Retry policy | `crates/plugins/models/phoenix-models/src/retry.rs`, `router.rs` | `retry::tests`, router retry test |
| Explicit fallback | `phoenix-core/src/model.rs`, `registry.rs`, `router.rs` | fallback configured/disabled tests |
| Execution limits | `phoenix-config/src/lib.rs`, `phoenix-agent/src/lib.rs` | config validation, step-limit and tool-error tests |
| Middleware | `phoenix-agent/src/middleware.rs`, `lib.rs` | middleware unit tests |
| Structured output | `phoenix-models/src/structured.rs` | structured parser tests |
| Route observability | `router.rs`, `phoenix-agent/src/lib.rs` | router trace tests; `degraded_routing_is_recorded_as_a_durable_event` |

See `PHOENIX_TEST_REPORT.md` for the exact commands and results.
