# Phoenix architecture

Phoenix is an independent Rust-first implementation inspired by Alpha's source-grounded behavior. Rust owns configuration, agent lifecycle, model dispatch, budgets, tool governance, persistence, API and recovery. The browser UI is served by the Rust API and speaks its versioned JSON/SSE contracts. Python is an optional isolated worker for capabilities whose ecosystem advantage is concrete (for example selected ML workloads); its failure cannot prevent core startup.

```text
Browser UI
   │ HTTP / SSE
Axum API ── auth / admission / observability
   ├── Agent runtime ── planner ── model router ── provider adapters
   │                 ├── tool registry ── policy / approval / sandbox
   │                 ├── memory retrieval
   │                 └── run events / checkpoints
   ├── Orchestration ── bounded subagents / tasks / goals
   └── SQLite repositories (initial local deployment)
          └── optional isolated Python worker (typed IPC)
```

Crate ownership is declared in `Cargo.toml`: `phoenix-core` owns domain contracts; config, security, storage, models, memory and observability are separate foundations; agent/runtime/API/CLI and protocol crates own the remaining vertical slices. Avoid dependency cycles; core knows no HTTP, SQL or provider implementation.

`phoenix-harness` owns the recursive agent harnessing slice: it optimises the *harness* around a model — the system prompt, the standing rules, the durable memory, the tool guidance, the skills, the sub-agents, the helper scripts and the hooks — with the model weights fixed. It owns the editable component tree, the evidence layout, the prompt packs, the budget ledger, the per-domain experience library, the parallel and sequential recursion, the blind selection and the reflection. It depends on the model router, the tool registry, the agent runtime and the store, and it adds no dependency of its own. The accounting is in [`HARNESS2_PARITY.md`](HARNESS2_PARITY.md).

`phoenix-plugins` supplies the reusable in-process extension kernel: versioned manifests, dependency-ordered activation, explicit permission grants, typed named services, per-plugin service visibility, lifecycle status and rollback. Native plugin implementations are trusted code linked into the local process. Tool/model/memory/UI implementations are not all migrated to independent plugin contributions yet; arbitrary native libraries are not loaded. Third-party plugins require a capability-limited WASM boundary before execution.

## Delivery boundaries

The current web slice provides truthful health, configured model descriptors, durable thread CRUD, synchronous model chat, memory create/search/delete UI and APIs, and a thread-scoped SSE endpoint backed by real OpenAI-compatible, Anthropic and Ollama provider deltas. Agent turns can retrieve bounded local workspace memories into the prompt; user/agent isolation, embedding setup and measured retrieval quality remain incomplete. Run/task cancellation APIs and the chat run-stop control exist. The browser still uses synchronous chat submission. Call-bound approval inbox and decision/resume APIs are available, but the browser has no approval-review panel. Artifact APIs, scheduler-task approval parking, task-worker CLI startup, planner decomposition, budgets, protocol adapters, desktop and channel bridges remain incomplete. Bind local development to loopback; the executable rejects non-loopback bindings until authenticated resource ownership is implemented.

Run events also have a cursor-based replay endpoint at `GET /api/runs/{run_id}/events/stream`, backed by SQLite sequence numbers and bounded polling batches. Chat approvals bind one pending request to the exact run/thread/tool/call/argument digest; the API hides stored arguments, decisions are one-time, expiry/cancellation/restart clear retained arguments, and resume rechecks the current tool policy and schema. Multi-call batches and scheduler-owned tasks remain fail-closed pending a safe continuation/lease design. Process tools have a Phoenix-owned `SandboxBackend` contract but no OS-enforced backend; `security.process_sandbox = "trusted_local"` is an explicit reduced-trust mode and must not be described as OS isolation. `os_enforced` requests fail config validation until a verified backend is supplied.
