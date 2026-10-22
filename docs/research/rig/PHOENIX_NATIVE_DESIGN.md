# Phoenix-Native Design

This is the design of the Rig-inspired capabilities implemented in Phoenix. It describes the
contracts and data flow as built, not a wish list. The implementation plan and test report
record status.

## 1. Design principles

1. **Extend Phoenix, don't replace it.** The work lives in `phoenix-core`, `phoenix-config`,
   `phoenix-models` and `phoenix-agent`. No duplicate model/agent/retrieval crates were added.
2. **Explicit over implicit.** Capability checks, retries, fallbacks, timeouts and middleware
   are configured and observable. Nothing silently switches provider or model.
3. **Bounded.** Steps, retries, delays, timeouts, tool-error streaks and traces all have
   ceilings validated by configuration.
4. **Typed failures.** Decisions use `PhoenixError` and `ErrorClass`, not string matching.
5. **Preserve public contracts.** `ChatResponse` did not gain routing fields; tracing is
   exposed through separate methods. Existing configuration remains valid.
6. **Do not weaken safety.** Middleware cannot grant permissions, approvals still apply, and
   route traces never contain credentials.
7. **No Rig dependency or source copy.** The implementation is Phoenix-authored.

## 2. Core model changes

### 2.1 `FallbackMode`

`phoenix-core/src/model.rs`:

```rust
pub enum FallbackMode {
    #[default]
    Disabled,
    Configured,
}
```

`ModelDescriptor` gains a serde-defaulted `fallback_mode` field. Semantics:

- `Disabled` — never use `fallbacks`.
- `Configured` — try only the ordered ids in `fallbacks` after a primary failure.
- Unset in configuration — inferred as `Configured` when `fallbacks` is non-empty, otherwise
  `Disabled`. This preserves historical behavior while making it explicit in the descriptor.

There is deliberately no `Automatic` mode. Phoenix never chooses a provider or model the
operator did not list.

### 2.2 `UnsupportedCapability`

`phoenix-core/src/error.rs` adds:

```rust
UnsupportedCapability {
    model: String,
    capability: String,
    detail: String,
}
```

It classifies as `ErrorClass::Validation` and maps to HTTP 400. It is also included in failure
classification as an invalid-input condition. This keeps capability refusals distinguishable
from provider outages.

## 3. Configuration

### 3.1 Provider retry

`ProviderConfig` adds:

| Field | Default | Validation |
| --- | --- | --- |
| `retry_base_delay_ms` | 250 | 1..=300000 |
| `retry_max_delay_ms` | 30000 | >= base, <= 3600000 |
| `retry_jitter` | true | boolean |

`max_retries` remains the count of retries (not attempts) and is capped at 12.

### 3.2 Model fallback

`ModelConfig` adds `fallback_mode: Option<FallbackMode>`. Validation:

- `Configured` with an empty list is an error.
- A fallback id must exist.
- A model cannot fall back to itself.
- Unknown ids and self-fallback are rejected at load time.

### 3.3 Agent execution

`AgentConfig` adds:

| Field | Default | Validation | Effect |
| --- | --- | --- | --- |
| `request_timeout_seconds` | 120 | 1..=3600 | Bounds one model request, including its stream |
| `max_consecutive_tool_errors` | 3 | <= 20; 0 disables | Stops a run stuck on failing tools |
| `strict_capabilities` | false | boolean | Treats `NotVerified` as an error |

`max_steps` remains the configured step ceiling but is now validated to `1..=100` and honored.

## 4. Retry policy (`phoenix-models/src/retry.rs`)

```rust
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
    pub jitter: bool,
}
```

Behavior:

- `max_attempts = max_retries + 1`.
- Delay for retry `n` is `min(base * 2^(n-1), max_delay)`.
- With jitter, the delay is uniformly chosen in `[delay/2, delay]` (a floor, not zero-jitter).
- A provider `retry-after` hint is clamped to `max_delay` and is **not** jittered.
- Only errors whose `ErrorClass::is_retryable()` is true are retried. Validation, permission
  and approval errors are terminal.
- The configured delay is recorded in `RouterAttempt.retry_after_ms` for observability.

The policy is pure and unit-tested independently of network I/O.

## 5. Capability negotiation (`phoenix-models/src/capabilities.rs`)

### 5.1 Needs and inspection

`inspect(descriptor, request)` derives the needs implied by the request:

- text input/output (always);
- streaming when `request.stream`;
- tool calling when tools are present or `tool_choice` requires them;
- structured output when `response_format` is JSON object/schema;
- image input when any message part is an image;
- file input when any message part is a file;
- context window from estimated message + tool tokens;
- output limit from `max_tokens`.

The estimate is deliberately conservative and cheap; it is a preflight guard, not a
tokenizer. It never mutates the request.

### 5.2 Enforcement

`enforce(descriptor, request, strict)` returns a `CapabilityReport` or
`PhoenixError::UnsupportedCapability`.

| State | Permissive (default) | Strict |
| --- | --- | --- |
| `Supported` | allow | allow |
| `Unsupported` | error | error |
| `Unknown` | allow with warning | error |
| `NotVerified` | allow with warning | error |
| Context window exceeded / close | error | error |
| Output limit exceeded | error | error |

No feature is silently removed. If the caller asked for tools, an image or a schema and the
model cannot do it, the request fails before dispatch.

## 6. Router (`phoenix-models/src/router.rs`)

### 6.1 Flow

```text
resolve model id
  └─ descriptor lookup
      └─ capability inspect/enforce
          └─ provider lookup + circuit breaker
              └─ retry loop (retryable failures only)
                  └─ success: cost estimate + usage sink + trace
                  └─ terminal failure
                      └─ FallbackMode::Configured?
                          ├─ no: return original error
                          └─ yes: try each configured fallback in order
                              └─ success: mark trace.fallback_used
                              └─ all fail: return the original primary error
```

Fallbacks are attempted only for a failed request, never pre-emptively. A fallback inherits
the same request (with its own upstream model name) and is itself capability-checked and
retried only where the call path permits it.

### 6.2 Traces

```rust
pub struct RouterTrace {
    pub requested_model: String,
    pub served_model: Option<String>, // Phoenix model id
    pub fallback_used: bool,
    pub attempts: Vec<RouterAttempt>,
}

pub struct RouterAttempt {
    pub model_id: String,
    pub provider: String,
    pub attempt: u32,
    pub ok: bool,
    pub error: Option<String>,       // public message, no secrets
    pub retry_after_ms: Option<u64>,
    pub fallback: bool,
}
```

`complete_traced` and `stream_traced` return the trace. `complete`/`complete_with` and
`stream`/`stream_with` remain as compatibility wrappers that discard it. `ChatResponse` is
unchanged, so existing struct literals and API serialization do not break.

### 6.3 Observability

- Every retry logs a warning with provider, model, attempt, delay and public error.
- Every fallback logs the requested and served model.
- The agent writes a durable `model.routing` event when `fallback_used` is true or an attempt
  count above one occurred. Payload is the serialized `RouterTrace`.
- Usage is recorded through an awaited sink on success and failure, so accounting cannot be
  lost to a detached task.
- The circuit breaker records success, retryable failure or trip according to the error
  class; a malformed client request does not mark the provider unhealthy.

## 7. Agent execution policy (`phoenix-agent/src/lib.rs`)

### 7.1 Steps

The loop uses:

```rust
let step_limit = self.config.agent.max_steps.clamp(1, 100) as usize;
for step in 0..=step_limit { ... }
```

The extra defensive clamp protects embedders that construct `Config` directly instead of
loading and validating it. `max_steps = 9` now permits ten model calls (steps 0 through 9),
where the previous `clamp(1, 8)` stopped after nine. Reaching the limit with a tool call
returns `BudgetExhausted`, unchanged.

### 7.2 Request timeout

A deadline is computed before each model call:

- non-streaming: `sleep_until(deadline)` competes with cancellation and the provider call;
- streaming: the same deadline applies to opening the stream and to every chunk, so a stream
  that stalls mid-response is also bounded.

On expiry the run fails with `PhoenixError::Timeout("model request exceeded
agent.request_timeout_seconds (Ns)")`. The timeout is per model request, not per turn.
Cancellation still wins over the timeout and reports `PhoenixError::Cancelled`.

### 7.3 Consecutive tool errors

After each tool result:

- an error output increments `consecutive_tool_errors`;
- a non-error output resets it to zero;
- when the configured limit is positive and reached, the run fails with
  `PhoenixError::Tool { tool, message }`.

The tool result is persisted in the transcript and the completion event is recorded before
the failure, so the run remains auditable. `0` disables the guard.

### 7.4 Cancellation

Existing `CancellationToken` handling is unchanged. Cancellation wins over a timeout and
returns `PhoenixError::Cancelled`; dropping a stream still records the interrupted turn as
before.

## 8. Middleware (`phoenix-agent/src/middleware.rs`)

### 8.1 API

```rust
pub struct MiddlewareContext {
    pub thread_id: String,
    pub run_id: String,
    pub model: String, // Phoenix model id
    pub step: usize,
}

pub enum ToolGate {
    Allow,
    Deny(String),
}

pub trait AgentMiddleware: Send + Sync + 'static {
    fn on_model_request(&self, _: &MiddlewareContext, _: &mut ChatRequest) {}
    fn on_model_response(&self, _: &MiddlewareContext, _: &ChatResponse) {}
    fn on_tool_call(&self, _: &MiddlewareContext, _: &ToolCall) -> ToolGate { ToolGate::Allow }
    fn on_tool_result(&self, _: &MiddlewareContext, _: &ToolCall, _: &ToolOutput) {}
}
```

`MiddlewareStack` is ordered and cloneable. The first `Deny` short-circuits the chain.

### 8.2 Guarantees and limits

- Callbacks are synchronous and infallible; a panicking middleware is a host bug, not a
  provider-visible failure. Implementations are documented to be cheap.
- Every callback runs inside `catch_unwind`. A panicking middleware is reported at `error`
  level and treated as having done nothing, so a broken observer cannot abort a run. A
  panicking tool gate is treated as "no opinion" (`Allow`); the tool registry's policy and
  the approval flow still decide, so the call is neither silently enabled nor silently
  blocked by the panic.
- `on_model_request` runs after the request is fully built (tools, max tokens, reasoning
  effort) and before hooks/dispatch, so it sees the real request.
- The tool set is protected: middleware may tune sampling parameters or the token budget,
  but it cannot add or remove a tool. The original tool list is captured before the
  callbacks and restored if the names differ, and the change is reported at `warn` level.
  A tool the registry never offered therefore cannot reach a provider or a dispatcher.
- `on_model_response` runs after normalization and before usage accounting/events.
- `on_tool_call` runs in the agent loop before approval resolution. A denied call is
  converted to a `ToolCallResult::Denied` outcome and is **not** dispatched. The denial is
  written to the transcript so the model can see why the call was refused, and it is
  recorded as a `tool.denied` run event.
- `on_tool_result` receives the terminal output, including failures and denials.
- Middleware cannot add tools, grant approvals, widen policy or persist itself. It is
  process-local and installed per runner.

External `phoenix-hooks` command hooks remain in place. They are complementary: command hooks
are operator-authored and can block `PreToolUse`; middleware is trusted, in-process code.

## 9. Structured output (`phoenix-models/src/structured.rs`)

- `json_schema_format(name, schema)` builds `ResponseFormat::JsonSchema`.
- `with_json_schema(request, name, schema)` sets it and returns the request.
- `extract_json_text` strips one leading/trailing Markdown fence, including a language tag,
  and trims whitespace. It does not repair JSON.
- `parse_structured::<T>` deserializes the payload and maps failure to
  `PhoenixError::Invalid` with the serde error detail.
- `parse_structured_response` is the `ChatResponse` convenience wrapper.

Capability enforcement already refuses a JSON-schema request when the descriptor marks
structured output unsupported.

## 10. Failure semantics

| Condition | Error | HTTP / class |
| --- | --- | --- |
| Explicitly unsupported capability | `UnsupportedCapability` | 400 / Validation |
| Unverified capability in strict mode | `UnsupportedCapability` | 400 / Validation |
| Context window or output limit exceeded | `UnsupportedCapability` | 400 / Validation |
| Retryable provider failure after attempts | original `Provider`/`RateLimited`/`Timeout` | provider class |
| Fallback disabled or exhausted | original primary error | original class |
| Model request timeout | `Timeout` | 504-equivalent / Timeout |
| Consecutive tool-error ceiling | `Tool` | Tool |
| Step ceiling | `BudgetExhausted` | Budget |
| Cancellation | `Cancelled` | Cancelled |

## 11. Compatibility notes

- `ChatResponse` unchanged; new routing data is opt-in via `*_traced`.
- `ModelDescriptor` gains one serde-defaulted field; older serialized descriptors load as
  `Disabled`.
- `ProviderConfig`/`ModelConfig`/`AgentConfig` gain fields with defaults; older TOML loads
  unchanged.
- Non-empty `fallbacks` without `fallback_mode` keeps the historical `Configured` behavior,
  but switches are now logged and traced.
- The only intentional behavioral change is that `agent.max_steps` above 8 is now honored.
  This is the documented fix, not an accident.
- Defaults keep `strict_capabilities = false`, so existing deployments do not start failing
  on `NotVerified` metadata.

## 12. Security and privacy

- `RouterAttempt.error` uses `PhoenixError::public_message`, not a raw provider body.
- No header, URL or credential is added to a trace or event.
- Capture/redaction in `phoenix-models/src/capture.rs` is unchanged.
- Middleware receives the same request the provider will see; it must not log credentials.
  Documentation states this, and the agent does not serialize middleware state.
- Route events are written through the existing durable event store, so they are subject to
  the same access model as other run events.
