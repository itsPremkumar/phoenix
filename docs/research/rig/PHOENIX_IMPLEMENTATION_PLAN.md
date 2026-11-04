# Phoenix Implementation Plan

Status as of 2026-10-20. Every phase below was implemented and compiled; test status is in
`PHOENIX_TEST_REPORT.md`. Deferred work is explicit.

## 1. Goals and acceptance criteria

The milestone was to add a small set of high-leverage runtime capabilities inspired by Rig
without making Rig a dependency:

1. Capability negotiation before dispatch.
2. Configurable retry/backoff with `retry-after`.
3. Explicit, observable fallback.
4. Configurable agent execution limits.
5. In-process middleware/hooks.
6. Structured-output helpers.
7. Bounded tool-error handling.
8. Documentation, tests and integration evidence.

Global acceptance criteria:

- `cargo check --workspace --all-targets` passes.
- Targeted unit tests for every changed crate pass.
- No new Rig dependency or copied source.
- Existing user changes and unrelated files are preserved.
- Every behavior is configurable, observable and documented.
- Unavailable credentials/hardware are reported, never simulated as passing integration tests.

## 2. Phase plan

### Phase 0 — Baseline and research

**Status: complete.**

- Record branch, commit, uncommitted state and crate layout.
- Run workspace check and targeted tests; record the pre-existing doctest failure.
- Clone Rig outside the Phoenix tree and inspect `rig-core`, `rig-agent`, catalog,
  structured output, hooks and run policy.
- Write `PHOENIX_BASELINE.md`, `RIG_ARCHITECTURE.md`, `RIG_FEATURE_AUDIT.md` and
  `RIG_REUSE_AND_LICENSE.md`.

Acceptance: baseline is reproducible from the documented commands; no source changes yet.

### Phase 1 — Core types and configuration

**Status: complete.**

Files:

- `crates/kernel/phoenix-core/src/model.rs` — `FallbackMode`, `ModelDescriptor.fallback_mode`.
- `crates/kernel/phoenix-core/src/error.rs` — `UnsupportedCapability`.
- `crates/kernel/phoenix-core/src/failure.rs` — classification for the new error.
- `crates/kernel/phoenix-core/src/lib.rs` — re-export `FallbackMode`.
- `crates/kernel/phoenix-config/src/lib.rs` — retry, fallback and agent-limit fields, defaults,
  validation.
- `crates/hosts/phoenix-api/src/lib.rs` — map `UnsupportedCapability` to HTTP 400.

Acceptance: old TOML still loads; invalid values produce path-specific validation errors;
`FallbackMode` serializes as `disabled`/`configured`.

### Phase 2 — Retry policy

**Status: complete.**

Files:

- `crates/plugins/models/phoenix-models/src/retry.rs` (new).
- `crates/plugins/models/phoenix-models/src/lib.rs` — export `RetryPolicy`.

Behavior: exponential base, max delay, full-jitter band, `retry-after` precedence, attempt
counting, pure delay math.

Tests: attempt counting, exponential growth and cap, jitter bounds, provider-hint precedence
and clamping.

Acceptance: no network is needed to test the policy; invalid config is rejected before a
provider call.

### Phase 3 — Capability negotiation

**Status: complete.**

Files:

- `crates/plugins/models/phoenix-models/src/capabilities.rs` (new).
- `crates/plugins/models/phoenix-models/src/lib.rs` — export inspect/enforce/report types.
- `crates/plugins/models/phoenix-models/src/router.rs` — enforce before dispatch for completion and stream.

Behavior: tri-state interpretation, context/output checks, strict vs permissive, no silent
feature removal.

Tests: supported request passes; explicitly unsupported tool call is refused before the
provider is called; strict mode refuses `NotVerified`; permissive mode warns; context/output
limits fail.

Acceptance: provider `complete_calls` counter stays at zero when a capability is refused.

### Phase 4 — Router resilience and fallback

**Status: complete.**

Files:

- `crates/plugins/models/phoenix-models/src/router.rs`.
- `crates/plugins/models/phoenix-models/src/registry.rs` — infer `FallbackMode` from legacy `fallbacks`.

Behavior:

- Configurable retry with trace entries.
- Awaited usage sink on success and failure.
- Circuit-breaker updates by error class.
- Fallback only under `FallbackMode::Configured`.
- Fallback ids tried in order; original error returned if all fail.
- `RouterTrace` and `complete_traced`/`stream_traced`.
- Disabled providers are not registered.

Tests: router resolves and calls provider; retry trace; fallback configured; fallback
explicitly disabled; unsupported capability refusal.

Acceptance: no silent fallback; every switch is visible in a trace and a log.

### Phase 5 — Agent execution limits

**Status: complete.**

Files:

- `crates/plugins/agents/phoenix-agent/src/lib.rs`.

Behavior:

- `max_steps` used from validated config (defensive `1..=100` clamp).
- Per-model-request timeout for streaming and non-streaming paths.
- Consecutive tool-error ceiling with success reset.
- Tool result persisted before the ceiling failure.

Tests:

- `configured_max_steps_above_the_historical_cap_is_honored` (10 model calls with
  `max_steps = 9`).
- `consecutive_tool_errors_stop_the_run_at_the_configured_limit` (2 failures, no third
  request).
- `a_model_request_that_never_answers_fails_with_a_timeout` (a provider that never answers
  ends the run with `PhoenixError::Timeout` at the configured deadline).

Acceptance: the historical `clamp(1, 8)` no longer limits configuration; a stuck tool loop
fails with a typed error.

### Phase 6 — Native middleware

**Status: complete, with hardening.**

Files:

- `crates/plugins/agents/phoenix-agent/src/middleware.rs` (new).
- `crates/plugins/agents/phoenix-agent/src/lib.rs` — field, builder methods, loop integration.

Behavior: ordered model-request/response and tool-call/result callbacks; first denial wins;
denied calls are reported to the model, never dispatched.

Hardening added after the first review round:

- every callback runs inside `catch_unwind`, so a panicking middleware is reported and
  ignored instead of aborting the run;
- the tool set of a model request is captured before the callbacks and restored if a
  middleware changes it, so middleware cannot smuggle a tool past the registry;
- a panicking tool gate is treated as "no opinion" (`Allow`), leaving the decision to the
  registry's policy and the approval flow.

Tests: insertion order for callbacks; first denial short-circuits later middleware; a
panicking middleware is ignored; a middleware cannot add tools; and, end to end, a denied
tool call never reaches the registry, is written to the transcript with its reason, is
recorded as a `tool.denied` event and lets the run continue.

Acceptance: a denied tool call does not reach the registry; middleware cannot bypass
approvals or policy.

### Phase 7 — Structured output helpers

**Status: complete.**

Files:

- `crates/plugins/models/phoenix-models/src/structured.rs` (new).
- `crates/plugins/models/phoenix-models/src/lib.rs` — exports.

Behavior: schema format builder, request builder, one-fence extraction, typed parse with
`PhoenixError::Invalid`.

Tests: plain JSON, language-tagged fence, untagged fence, invalid JSON, request format.

Acceptance: parsing is deterministic and never silently repairs malformed JSON.

### Phase 8 — Route observability

**Status: complete.**

Files:

- `crates/plugins/agents/phoenix-agent/src/lib.rs` — `observe_route`.

Behavior: `model.routing` durable event when fallback was used or more than one attempt
occurred; structured payload is the trace. Existing run events are unchanged.

Acceptance: a configured fallback is visible to API/UI consumers without reading server logs.

### Phase 9 — Documentation and examples

**Status: complete.**

Files:

- `docs/research/rig/*.md` (eight documents).
- `phoenix.toml.example` — retry, fallback, agent-limit examples.
- `THIRD_PARTY_NOTICES.md` — Rig research attribution.
- `docs/PHOENIX_ARCHITECTURE.md` — runtime section (see integration report).

Acceptance: an operator can enable/disable each behavior from the example and understands
its failure semantics.

### Phase 10 — Verification

**Status: complete for the available environment.**

- Workspace check and targeted tests.
- Record exact counts and logs.
- Separate executed tests from unavailable integration tests.
- Do not claim live-provider, audio/video or hardware-sandbox coverage.

## 3. Work breakdown by risk

| Risk | Mitigation | Status |
| --- | --- | --- |
| Breaking `ChatResponse` literals | Keep routing out of `ChatResponse`; add traced methods | Done |
| Breaking old TOML | Defaults + `Option<FallbackMode>`; inference from non-empty list | Done |
| Silent behavior change in fallback | `Configured` required; trace + event + warn log | Done |
| Runaway steps | Config validation 1..=100 plus defensive clamp | Done |
| Hanging provider | Per-request deadline on stream and non-stream paths | Done |
| Tool-error storm | Consecutive-error ceiling | Done |
| Middleware bypassing policy | Denial only; registry policy/approvals still run | Done |
| Copying Rig | Clean-room implementation; provenance audit | Done |
| Unrelated formatting churn | No workspace `cargo fmt`; targeted edits only | Done |
| User work overwritten | User-owned files identified and left untouched | Done |

## 4. Deferred roadmap

These are intentionally outside this milestone:

1. **Vector store / retrieval abstraction.** Revisit only with a concrete product requirement;
   Phoenix memory remains SQLite-backed.
2. **Embeddings abstraction.** Existing `ChatProvider::embeddings` is sufficient.
3. **Audio, transcription and rerank.** No product surface yet.
4. **Rig-style output-tool reprompt loop.** The typed parser covers current callers; a
   reprompt loop would need its own budget and UX design.
5. **Provider breadth.** Bedrock/Vertex/gRPC are independent provider work.
6. **Middleware persistence/configuration.** Middleware is process-local by design; exposing
   arbitrary Rust callbacks through TOML would be a security boundary change.
7. **Route trace persistence schema.** The event payload is JSON for now; a dedicated table
   would be a storage migration.

## 5. Rollout notes

- Existing deployments keep working with default config.
- Operators who relied on `fallbacks` without `fallback_mode` keep that behavior, but now see
  a warning log and a `model.routing` event.
- Operators who set `agent.max_steps` above 8 will see longer runs; this is the intended fix.
- Set `strict_capabilities = true` only after auditing model descriptors, because
  `NotVerified` becomes a hard failure.
- Set `max_consecutive_tool_errors = 0` only for workloads that intentionally tolerate long
  failure sequences; the default 3 is the safe choice.
