# Rig Architecture (Upstream Research)

This document summarizes the parts of Rig that informed the Phoenix-native design. It is a
research record, not a dependency proposal.

## 1. Provenance

| Field | Value |
| --- | --- |
| Project | Rig (`0xPlaygrounds/rig`) |
| Repository | https://github.com/0xPlaygrounds/rig |
| Commit inspected | `a9b6ff9b989d605c978e3dceb1e5dbfc8022503c` |
| Workspace version | `0.45.0` |
| Release date | 2026-10-19 |
| Edition | 2024 |
| Declared MSRV | 1.97.1 |
| License | MIT, `Copyright (c) 2024, Playgrounds Analytics Inc.` |

The clone lived at
`C:\Users\PREM KUMAR\AppData\Local\Temp\opencode\rig-upstream`, outside the Phoenix
production tree. It was used only for reading, never as a build dependency or a source of
copied files. See `RIG_REUSE_AND_LICENSE.md`.

## 2. Workspace shape

Rig is a multi-crate workspace under `crates/`:

- `rig-core` — provider-independent runtime primitives.
- `rig-agent` — the agent builder, runner, hooks, tools, memory, streaming and typed
  extraction.
- `rig-derive` — the `rig_tool` macro used to derive tool definitions from Rust functions.
- `rig-harness` and `rig-harness-protocol` — an evaluation/harness layer.
- `rig-ecs` — an entity-component-system integration.
- Provider crates exist both inside `rig-core/src/providers/` (OpenAI, Anthropic, Azure,
  Gemini, Cohere, DeepSeek, Groq, Mistral, Ollama, OpenRouter, Perplexity, Together, xAI,
  etc.) and as protocol-specific crates (`rig-bedrock`, `rig-vertexai`, `rig-gemini-grpc`,
  `rig-rmcp`).
- Vector-store crates: `rig-lancedb`, `rig-milvus`, `rig-mongodb`, `rig-neo4j`,
  `rig-postgres`, `rig-qdrant`, `rig-s3vectors`, `rig-scylladb`, `rig-sqlite`,
  `rig-surrealdb`, `rig-helixdb`, `rig-vectorize`, `rig-fastembed`, `rig-candle`.
- Transport/integration crates: `rig-http`, `rig-reqwest`, `rig-tungstenite`,
  `rig-cassette`, `rig-memory`.

The workspace is deliberately broad: Rig is a library ecosystem for many providers, stores
and harnesses, not a single opinionated application. Phoenix is the opposite: an application
with a curated set of providers and a durable run model. This difference is central to the
reuse decision.

## 3. `rig-core`: provider-independent primitives

### 3.1 Completion model

`crates/rig-core/src/completion/` contains the normalized request path:

- `request.rs` — `CompletionRequest` and generation options.
- `message.rs`, `prompt.rs`, `history.rs` — message/prompt normalization.
- `options/` — sampling, tool choice, structured output and provider-specific options.
- `cache_cost.rs` — cache-aware cost accounting.
- `handle.rs` — the completion-model handle used by agents.

The design separates a provider-independent request from each provider's wire format. Provider
modules under `crates/rig-core/src/providers/<name>/` implement the translation and streaming
parser.

### 3.2 Model catalog and capability facts

`crates/rig-core/src/catalog/` is a curated model-facts layer:

- `spec.rs` defines `ModelSpec`: provider, context window, input modalities, tool support,
  reasoning/caching support, pricing and other facts.
- `models.json` is a generated data table.
- `lookup.rs` / `read.rs` provide lookup and update/override mechanics.
- `connector.rs` and `facts.rs` describe catalog connectors and facts.

Requests are checked against these facts (`catalog/spec.rs` imports
`completion::options::CatalogRefusal` and `UnsupportedOption`), so a request that asks for an
unsupported option can be refused or normalized before dispatch. This is the architectural
ancestor of Phoenix's capability negotiation, but Phoenix keeps its own smaller descriptor
model and does not import Rig's catalog.

### 3.3 Errors and retryability

`crates/rig-core/src/error/` models provider failures with:

- an error kind and machine-readable code;
- the HTTP status and refusal flag;
- a `retryable` bit;
- a parsed `retry-after` header;
- a source chain and a public message.

`crates/rig-core/src/effect/` records the effect of an operation (including whether it is
retryable). This is a richer error taxonomy than a plain `thiserror` enum and is used by
provider clients to decide whether a retry is safe.

### 3.4 Structured output

`crates/rig-core/src/structured_output.rs` centralizes the model-facing contract:

- an output-tool name (`final_result`, numbered on collision);
- augmentation text that tells the model to call the output tool;
- prompted-JSON augmentation with a rendered schema;
- reprompts for a text answer or missing required fields;
- required-field checking on the final answer.

`rig-agent/src/extractor/` builds on this to extract typed values from a run, including a
`final_result` tool call and a typed patch/response path.

### 3.5 Other core surfaces

- `vector_store/` — a trait-based vector store abstraction with many adapters.
- `embeddings/`, `image_generation/`, `audio_generation/`, `transcription/`, `rerank.rs` —
  modality-specific traits.
- `observe/` and `telemetry/` — tracing and usage observation.
- `streaming/` — stream event types and parsing helpers.
- `redact.rs` — secret redaction for provider payloads.
- `loaders/`, `conversation/`, `client/`, `driver/`, `operation/`, `wire/` — supporting
  abstractions for documents, conversations, clients and operations.

## 4. `rig-agent`: the agent runtime

`crates/rig-agent/src/lib.rs` exposes `agent`, `completion`, `extractor`, `handlers`,
`integrations`, `prelude`, `run`, `streaming`, `tool` and `test_utils`.

### 4.1 Builder and runner

- `agent/builder.rs` constructs an agent from a model, preamble, tools, context documents,
  memory and hooks.
- `agent/runner.rs` executes a prompt: it builds the request, calls the completion model,
  parses tool calls, dispatches tools, appends results and loops until a final answer.
- `agent/engine.rs` holds the execution engine.
- `agent/typed.rs` and `agent/completion.rs` provide typed prompt responses.
- `agent/streaming.rs` provides a streaming run path.

The builder/runner split keeps construction declarative and makes the run path testable with
mock models.

### 4.2 Hooks

`crates/rig-agent/src/agent/hook.rs` defines hooks that can observe and influence a run:

- `on_dispatch` returns a `DispatchAction` (allow, rewrite arguments, skip);
- `on_outcome` returns an `OutcomeAction`;
- `on_invalid_tool_call` handles malformed tool calls;
- `HookContext` carries run/step identity.

This is richer than an observation-only callback: a hook can rewrite or skip a tool call. The
Phoenix design borrows the lifecycle shape but deliberately keeps its native middleware
observation-only except for an explicit allow/deny gate, because Phoenix's tool registry
already owns policy and approvals.

### 4.3 Tools

`agent/tool.rs` and the `rig-derive` `rig_tool` macro provide typed tool definitions,
argument validation and JSON-schema generation. `rig-agent/src/tool/` contains tool-set
composition and execution helpers.

### 4.4 Run policy and transcript

`rig-agent/src/run/` separates:

- `policy.rs` — what the run is allowed to do;
- `calls.rs`, `batch.rs` — tool-call grouping and execution;
- `streamed.rs` — streaming tool calls;
- `output.rs` — final-output handling;
- `transcript.rs` — message history;
- `prepare.rs`, `spec.rs`, `committed.rs`, `patch.rs` — request preparation, run
  specification and committed-state bookkeeping.

This decomposition is a useful model for keeping an agent loop understandable. Phoenix's loop
is older and more monolithic; the native work therefore adds small, testable modules rather
than rewriting it.

### 4.5 Memory and extraction

`agent/memory.rs` integrates vector-store memory into a run. `extractor/` turns a completed
run into a typed value, including a structured final result. Phoenix already has
`phoenix-memory` and a durable transcript; it did not adopt Rig's vector-store design.

## 5. Execution flow (conceptual)

1. Build an agent with a model, preamble, tools, memory and hooks.
2. Start a run with a prompt and run policy.
3. Normalize the prompt/history into a completion request.
4. Resolve the model and check catalog facts/options.
5. Call the provider (with provider-specific retry/error handling).
6. Parse text, reasoning and tool calls from the response or stream.
7. Dispatch tool calls through hooks and the tool set.
8. Append tool results to the transcript and repeat.
9. Stop on a final answer, a structured output tool call, a policy refusal or an error.
10. Emit telemetry and return the typed or text result.

## 6. What is strong, and what does not fit Phoenix

### Strong ideas worth adopting in spirit

- A single normalized completion request shared by all providers.
- Capability facts checked **before** dispatch, not discovered from provider errors.
- A retry policy driven by an explicit retryable classification and `retry-after`.
- A builder/runner split with a clear run lifecycle.
- Hooks at model and tool boundaries.
- Structured output treated as a first-class contract with reprompts.
- Bounded, observable execution rather than unbounded loops.

### Why Rig is not a dependency

- Rig's workspace assumes edition 2024 and MSRV 1.97.1; Phoenix declares edition 2021 and
  MSRV 1.82. Raising Phoenix's MSRV for a library dependency would be a product decision, not
  an implementation detail.
- Rig's provider, vector-store and integration graph is much larger than Phoenix's curated
  surface. Pulling it in would add crates and features Phoenix does not use.
- Phoenix already owns model routing, agent execution, tools, memory, storage and
  observability. A wrapper around Rig would create two sources of truth for those concerns.
- Phoenix's safety model depends on its own tool policy, approvals and audit stream. Rig's
  hooks and tool execution would have to be bridged rather than adopted wholesale.

The resulting decision is recorded in `RIG_FEATURE_AUDIT.md` and
`RIG_REUSE_AND_LICENSE.md`: study the architecture, implement the missing capabilities in
Phoenix's own crates, and keep Rig out of the production dependency graph.
