# Model routing

## Overview and purpose

The model layer separates **model facts** (catalog: id, context window,
capabilities, pricing, fallbacks) from **provider implementations** (wire
protocols) and from **selection** (operator profile). The router picks a
model, enforces capabilities, applies circuit breakers and retries, records
usage and cost, and streams responses.

Primary crates: `crates/plugins/models/phoenix-models` and
`crates/plugins/models/phoenix-model-providers`, plus the provider contract
crates under `crates/contracts/` and `phoenix-ai-*` under
`crates/plugins/agents/`.

## Responsibilities

- Load and resolve the model catalog (aliases → canonical ids).
- Build `ModelRouter` for a given operator configuration.
- Enforce requested capabilities before dispatch.
- Apply retries, backoff and circuit breakers.
- Track token usage and estimated cost per run and per budget tree.
- Stream responses and tool-call deltas.
- Fall back only when explicitly configured.

## Important types and traits

- `ChatRequest`, `ChatResponse`, `ChatChunk` —
  `phoenix-models/src/types.rs:55-135`.
- `ModelDescriptor`, `Capabilities`, `Usage`, `Pricing`, `FallbackMode` —
  `phoenix-core/src/model.rs:99-247`.
- `ChatProvider` trait (`phoenix-models/src/provider.rs:7-30`), implemented by
  `ProviderAdapter` (`adapters.rs:407-467`).
- Provider trait + process-global registry for the A-stack
  (`phoenix-ai-types/src/registry.rs:7-72`).
- `ModelRegistry` (`phoenix-models/src/registry.rs:124`), `ModelRouter`
  (`router.rs:58-75`), `RouterTrace`, `RouterAttempt` (`router.rs:30-58`).

## Request flow

```mermaid
flowchart LR
  REQ[Agent request] --> CAPS[capability needs]
  CAPS --> ROUTER[ModelRouter.try_model]
  ROUTER --> CB{circuit breaker}
  CB -->|open| FAIL[error / configured fallback]
  CB -->|closed| ADAPTER[ChatProvider adapter]
  ADAPTER --> WIRE[OpenAI-compatible / Anthropic / Gemini / Ollama]
  WIRE --> STREAM[SSE stream]
  STREAM --> USAGE[usage + cost sink]
  USAGE --> AGENT[Agent loop]
```

## Key behaviors (source)

- Capability enforcement at `router.rs:566`; requests derive needs
  (`capabilities.rs:87-200`) and are checked (`:202-236`); `strict_capabilities`
  escalates "not verified" to an error (`router.rs:363`).
- Retries with backoff at `router.rs:639-680`; circuit breakers at
  `:574-582`.
- Usage accounting `:601-609`, cost estimation `:594-599`, usage sink
  `:931-959`.
- Fallback only when `fallback_mode == Configured` (`:488-490`), then iterating
  `desc.fallbacks` (`:496-523`). Tests prove fallback is refused when disabled.
- Streaming path `stream_traced` / `open_stream` (`:724-930`).

## Configuration authority

- `config/models.toml` and `config/providers.toml` are the catalog
  authorities; `operator.toml` selects the default model and caps.
- Invariants I1–I10 and the authority map are in
  [`../ARCHITECTURE.md`](../ARCHITECTURE.md).

Current catalog state (verified in this audit): 9,049 `[[models]]` blocks
(9,023 enabled), 9,047 case-insensitive unique ids, 260 providers. Headline
documentation still says 8,875 / 232; that is stale and should be regenerated.

## Dependencies

`phoenix-models` depends on `phoenix-ai-types` and `phoenix-provider-contracts`;
`phoenix-model-providers` implements provider adapters; `phoenix-agent` consumes
the router through the plugin runtime.

## Error handling

Typed provider errors are classified (rate limit, auth, context overflow,
transient transport) and mapped into router outcomes; retryable failures are
retried, others surface to the agent loop, which can self-heal or terminate the
run. Errors do not include secret values.

## Security considerations

API keys are referenced by environment variable name (`api_key_env`) and
resolved at request time; values never live in tracked config. Outbound HTTP
goes through the configured client with rustls and, where enabled, the
outbound proxy.

## Testing

`phoenix-models` 209 test attributes, `phoenix-model-providers` 298,
`phoenix-ai-providers` 257, `phoenix-ai-oauth` 80, `phoenix-ai-utils` 50.

## Current limitations

- Two provider stacks coexist (legacy `phoenix-agent-ai` facade and the newer
  `phoenix-ai-*` crates).
- Gemini streaming is not implemented in `ProviderAdapter`.
- Case-colliding model ids violate I1 and must be resolved in the catalog.
- A stale duplicated stream test exists in `phoenix-agent-ai`.

## Related documentation

- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`../ARCHITECTURE.md`](../ARCHITECTURE.md)
- [`../user/MODEL_PROVIDERS.md`](../user/MODEL_PROVIDERS.md)
