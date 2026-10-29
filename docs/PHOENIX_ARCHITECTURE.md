# Phoenix architecture

Phoenix is a Rust-first, plugin-oriented local AI-agent platform. Rust owns configuration, agent lifecycle, model dispatch, budgets, tool governance, persistence, API and recovery. The browser UI is served by the Rust API and speaks its versioned JSON/SSE contracts. SurrealDB is the selected primary application database; SQLite remains in compatibility adapters and domains whose migration is not yet complete. Python is an optional isolated worker for capabilities whose ecosystem advantage is concrete; its failure cannot prevent core startup.

```text
Browser UI
   │ HTTP / SSE
Axum API ── auth / admission / observability
   ├── Agent runtime ── planner ── model router ── provider adapters
   │                 ├── tool registry ── policy / approval / sandbox
   │                 ├── memory retrieval
   │                 └── run events / checkpoints
   ├── Plugin host ── linked / declarative / process-isolated contributions
   ├── Orchestration ── bounded subagents / tasks / goals / swarms
   └── SurrealDB primary repositories (SQLite compatibility adapters remain)
          └── optional isolated Python worker (typed IPC)
```

The plugin-first target, current implementation ledger, migration stages, compatibility rules and test/release gates are documented in [`architecture/PLUGIN_FIRST_PLATFORM.md`](architecture/PLUGIN_FIRST_PLATFORM.md). That document is authoritative where this overview describes older SQLite-era delivery boundaries. A subsystem is not considered migrated merely because its repository interface or plugin adapter exists; its startup composition, callers, persistence, recovery and tests must use the selected SurrealDB handle.

Crate ownership is declared in `Cargo.toml`: `phoenix-core` owns domain contracts; config, security, storage, models, memory and observability are separate foundations; agent/runtime/API/CLI and protocol crates own the remaining vertical slices. Avoid dependency cycles; core knows no HTTP, SQL or provider implementation.

`phoenix-harness` owns the recursive agent harnessing slice: it optimises the *harness* around a model — the system prompt, the standing rules, the durable memory, the tool guidance, the skills, the sub-agents, the helper scripts and the hooks — with the model weights fixed. It owns the editable component tree, the evidence layout, the prompt packs, the budget ledger, the per-domain experience library, the parallel and sequential recursion, the blind selection and the reflection. It depends on the model router, the tool registry, the agent runtime and the store, and it adds no dependency of its own. The accounting is in [`HARNESS2_PARITY.md`](HARNESS2_PARITY.md).

`phoenix-plugins` supplies the reusable extension kernel: linked and declarative contributions plus catalog-verified, process-isolated plugins; dependency-ordered activation; explicit permission grants; typed named services; per-plugin service visibility; lifecycle status and rollback. Linked Rust implementations are trusted code in the host process. Arbitrary native libraries are not loaded. The exact capability and migration status is tracked in the plugin-first platform ledger; third-party execution remains bounded by the plugin runtime actually selected and granted by the host.

## Delivery boundaries

The current web slice provides truthful health, configured model descriptors, durable thread CRUD, synchronous model chat, memory create/search/delete UI and APIs, and a thread-scoped SSE endpoint backed by real OpenAI-compatible, Anthropic and Ollama provider deltas. Agent turns can retrieve bounded local workspace memories into the prompt; user/agent isolation, embedding setup and measured retrieval quality remain incomplete. Run/task cancellation APIs and the chat run-stop control exist. The browser still uses synchronous chat submission. Call-bound approval inbox and decision/resume APIs are available, but the browser has no approval-review panel. Artifact APIs, scheduler-task approval parking, task-worker CLI startup, planner decomposition, budgets, protocol adapters, desktop and channel bridges remain incomplete. Bind local development to loopback; the executable rejects non-loopback bindings until authenticated resource ownership is implemented.

Run events also have a cursor-based replay endpoint at `GET /api/runs/{run_id}/events/stream`, backed by the selected run repository and bounded polling batches. Chat approvals bind one pending request to the exact run/thread/tool/call/argument digest; the API hides stored arguments, decisions are one-time, expiry/cancellation/restart clear retained arguments, and resume rechecks the current tool policy and schema. Multi-call batches and scheduler-owned tasks remain fail-closed pending a safe continuation/lease design. `phoenix-sandbox` provides OS-enforced process wrapping: Linux uses bubblewrap, macOS uses Seatbelt, and Windows uses its restricted-token helper for write boundaries. Windows cannot enforce deny-read or deny-network rules, so those requests now fail closed; a proxy configuration alone does not prevent direct network access there. `security.process_sandbox = "trusted_local"` remains an explicit reduced-trust mode and must not be described as OS isolation. `os_enforced` is accepted only when Phoenix detects the platform backend, and individual unsupported policies are rejected at wrap time.

## Model routing and agent execution bounds

`phoenix-models` enforces a model descriptor's declared capabilities before dispatch. An
explicitly unsupported request is refused with `PhoenixError::UnsupportedCapability`
(HTTP 400); a capability that is merely unverified is a warning by default and an error when
`agent.strict_capabilities = true`. Context-window and output-token limits are checked in the
same preflight. Phoenix never strips a requested feature or infers support from a model name.

Provider `max_retries` is backed by a bounded `RetryPolicy`: exponential delay, a configured
maximum, optional full jitter, and a provider `retry-after` hint that takes precedence and is
never jittered. Only errors classified as retryable are retried. Every attempt is recorded in
`RouterTrace` with the applied delay and a public error message.

Model fallback is explicit. `ModelDescriptor.fallback_mode` is `disabled` or `configured`; a
non-empty `fallbacks` list without an explicit mode is inferred as `configured` for backward
compatibility. Only the operator-authored ids are tried, in order, and only after the primary
fails. `complete_traced`/`stream_traced` expose `RouterTrace`; the agent emits a durable
`model.routing` event when a fallback was used or a request needed more than one attempt.

The agent loop honours `agent.max_steps` (validated to 1..=200), bounds each model request
with `agent.request_timeout_seconds`, and stops after `agent.max_consecutive_tool_errors`
consecutive failing tool results (a success resets the count; 0 disables the guard). Trusted
in-process middleware can observe model requests/responses and tool results and may deny a
tool call before dispatch; it cannot widen tool policy, approvals or permissions. External
`phoenix-hooks` command hooks remain available for operator-authored policy.

Structured-output callers can build a JSON-schema `ResponseFormat` and parse a typed value
with `phoenix_models::structured`; one Markdown code fence is tolerated, invalid JSON is
reported as a validation error, and nothing is silently repaired or replaced by another
model/provider.

## The context window archive

`phoenix-agent` owns the context window archive: when a conversation is compacted, the
complete set of messages the model was holding is written to the store, verbatim, and a
*lineage* — the numbered list of the windows that came before, each with the request
that opened it and the summary that replaced it — is carried into the system prompt. A
task that spans ten windows can therefore see the first one, and the model can read any
window back through `context_history`, `context_window_read` and
`context_history_search`. The archive is read-only from the model's side, is scoped to
its own thread, and is bounded by `agent.context_archive.max_windows`. The design is in
[`CONTEXT_WINDOW_ARCHIVE.md`](CONTEXT_WINDOW_ARCHIVE.md).

The design rationale, upstream research and verification record are in
[`docs/research/rig/`](research/rig/).
