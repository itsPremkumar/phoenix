# Third-party notices

## Swarms-RS

Phoenix's orchestration integration adapts source behavior from [The-Swarm-Corporation/swarms-rs](https://github.com/The-Swarm-Corporation/swarms-rs), reviewed at commit `ee1e74cb6e2c94775db88dddb311f2235e3fe9e3`:

- `crates/phoenix-orchestrator/src/flow.rs` adapts the stage/group grammar and flow validation from `swarms-rs/src/structs/rearrange.rs`, and bounded graph inspection (roots, paths, topological layers, and DOT output) from `swarms-rs/src/structs/graph_workflow.rs`.
- `crates/phoenix-orchestrator/src/lib.rs` passes bounded prerequisite results into dependent tasks, adapting the sequential output handoff in `swarms-rs/src/structs/sequential_workflow.rs`.
- `crates/phoenix-agent/src/lib.rs` adapts the distinct delegate/transfer semantics and unique model-tool naming from `swarms-rs/src/agent/delegation.rs`. Phoenix executes specialists as bounded, parent-linked runs through its existing `AgentRunner` rather than upstream's in-memory agent trait objects.
- Phoenix's `JoinSet` scheduler, conditional DAG routing, bot/swarm persistence, and bounded swarm outcome report cover the relevant concurrent, graph, batch, and result-collection patterns from `structs/concurrent_workflow.rs`, `structs/graph_workflow.rs`, `structs/execute_agent_batch.rs`, and `structs/swarms_router.rs`. Those Phoenix-owned implementations predate or are adapted independently of this source integration.

Copyright (c) The Swarm Corporation. The upstream repository contains an Apache License 2.0 text and the `swarms-rs` package manifest declares `Apache-2.0`; the README's License section also says MIT. Because those statements conflict, Phoenix retains the upstream Apache-2.0 license text at [`licenses/Apache-2.0-Swarms-RS.txt`](licenses/Apache-2.0-Swarms-RS.txt) and preserves attribution pending clarification from upstream. Adaptations are marked in source comments. Phoenix adds no Swarms-RS Cargo dependency and does not copy the upstream provider, tool/MCP, memory, persistence, or alternate agent-loop stack; Phoenix's corresponding crates remain authoritative.

## Prime Agent

Prime Agent (`PrimeIntellect-ai/prime-agent`) was inspected at `main`, commit `7cbffa77b38facd7c87277fa3c82bcadbe816880` (2026-10-19). Its root `LICENSE` and workspace metadata declare MIT, copyright Prime Intellect Ltd. 2025–2026; the license is preserved at [`licenses/Prime-Agent-MIT.txt`](licenses/Prime-Agent-MIT.txt).

No Prime source file is copied into Phoenix. The bounded recursive delegation configuration in `crates/phoenix-config/src/lib.rs` and its use by `crates/phoenix-agent/src/lib.rs` is Phoenix-authored and retains Phoenix's durable child-run, cancellation, policy, and shared-concurrency behavior. The source inventory and compatibility decisions are in [`docs/research/prime-agent-rust-analysis.md`](docs/research/prime-agent-rust-analysis.md) and [`docs/research/prime-agent-integration-matrix.md`](docs/research/prime-agent-integration-matrix.md). Prime's Rust application includes a Python kernel runtime; neither that code nor its wire protocol is redistributed by this change.

## Terax AI

Terax AI (`crynta/terax-ai`) was reviewed at commit `5502f826a6476556182ddbe1466ec2ba94c0fd47` (2026-10-19). The repository declares Apache-2.0 in `src-tauri/Cargo.toml` and ships the Apache License 2.0 text; that text is retained at [`licenses/Apache-2.0-Terax-AI.txt`](licenses/Apache-2.0-Terax-AI.txt).

Phoenix adapts five narrowly scoped backend mechanisms, rewritten for Phoenix's types, error model, and sandbox boundaries:

- `crates/phoenix-unified-exec/src/process.rs` adapts the Windows kill-on-close job object in `src-tauri/src/modules/proc/job.rs` and adds Unix process-group termination. Phoenix attaches containment to both pipe and PTY sessions, treats a refused job assignment as a logged fallback, and keeps `ProcessTree::drop` inert on Unix because there is no equivalent kernel object.
- `crates/phoenix-unified-exec/src/capture.rs` adapts the bounded concurrent draining and process-tree cleanup in `src-tauri/src/modules/proc/capture.rs`. Phoenix uses a 750 ms normal-exit drain grace, a 500 ms killed drain grace, per-stream byte caps, and partial output on timeout; the tool-facing structured result is unchanged apart from the added `truncated` field on timeout.
- `crates/phoenix-unified-exec/src/lib.rs` adapts PTY resize and size readback from `src-tauri/src/modules/pty/session.rs`. Phoenix exposes them through `SessionManager::resize` and `SessionManager::pty_size` with `NotTty` and `Resize` errors.
- `crates/phoenix-security/src/path.rs` adapts the same-directory temporary-file and rename pattern of `write_atomic` in `src-tauri/src/modules/fs/file.rs`. Phoenix keeps its existing path-jail checks, adds `sync_all`, preserves the replaced file's permissions, and rejects symlinks and multiply-linked targets before writing.
- `crates/phoenix-security/src/fs_ops.rs` adapts the recursive copy and no-clobber intent of `src-tauri/src/modules/fs/copy.rs` into a capability-handle walk with depth, entry and byte bounds. Phoenix creates each entry with `create_new`/`create_dir`, removes a partial destination on failure, and refuses symbolic links and hard-linked files instead of recreating links. The numeric-aware ordering in `crates/phoenix-security/src/path.rs` comes from `src-tauri/src/modules/fs/tree.rs`.

Phoenix adds no Terax Cargo dependency, does not link its Tauri application or IPC layer, and does not copy its terminal UI, control server, agent sessions, workspace/history registry, LSP/git/search modules, keyring storage, or window-presentation code. The source-to-Phoenix mapping, rejected components, behavior changes, and verification evidence are recorded in [`docs/TERAX_INTEGRATION_PLAN.md`](docs/TERAX_INTEGRATION_PLAN.md).

## Rig (research only)

Rig (`0xPlaygrounds/rig`) was reviewed for architecture at commit `a9b6ff9b989d605c978e3dceb1e5dbfc8022503c` (workspace version `0.45.0`, 2026-10-19). It is MIT-licensed, copyright Playgrounds Analytics Inc.

No Rig source file is copied into Phoenix and no Rig crate is a Cargo dependency. Rig's catalog/capability checks, retryability and `retry-after` handling, explicit fallback, agent hooks and structured-output contract informed the Phoenix-native design recorded in [`docs/research/rig/`](docs/research/rig/). The implementation was written against Phoenix's own types, configuration, policy, approvals, storage and event model. The license review, dependency audit and file-level provenance are in [`docs/research/rig/RIG_REUSE_AND_LICENSE.md`](docs/research/rig/RIG_REUSE_AND_LICENSE.md).

## Goose

Goose (`block/goose`) was reviewed at commit `7143dddf732be1b259f2fde83f225b44d10caf71` (2026-10-21). The repository ships the Apache License 2.0 text; that text is retained at [`licenses/Apache-2.0-Goose.txt`](licenses/Apache-2.0-Goose.txt).

**No Goose source file is copied into Phoenix, and no Goose crate is a Cargo dependency.** Phoenix's implementations are written against Phoenix's own types, configuration, policy, storage and event model. What Phoenix took from Goose is the *shape of the problem* — the recipe format, the Agent Client Protocol's method set, and the cross-provider tool-schema normalization — and the design record of that review is in [`docs/GOOSE_PARITY_PROGRAM.md`](docs/GOOSE_PARITY_PROGRAM.md).

The adaptations, all rewritten for Phoenix's boundaries:

- `crates/phoenix-recipes/src/manifest.rs` adopts Goose's recipe schema — the same top-level keys, the same parameter requirements and input types, the same retry and success-check model — so a recipe written for the reference implementation loads here unchanged. Phoenix adds the `tools`, `agents`, `outputs` and `steps` keys, accepts `goose_provider`/`goose_model` as aliases, and reports unknown keys as warnings rather than failing.
- `crates/phoenix-recipes/src/validate.rs` adopts the reference implementation's validation rules (the parameter count and size limits, the file-parameter-without-default rule, the optional-parameter-needs-default rule, the declared-versus-referenced parameter checks) and adds Phoenix's own rules for the keys it introduces.
- `crates/phoenix-recipes/src/template.rs` implements a small, safe template engine rather than embedding a general-purpose template language: `{{ parameter }}`, conditionals, loops and a directory-sandboxed `{% include %}`, with an undefined variable as an error rather than an empty string.
- `crates/phoenix-recipes/src/plan.rs` compiles a recipe into Phoenix's own plan-graph shape (`{"nodes": …, "edges": …}`), which the existing workflow engine already executes.
- `crates/phoenix-acp/` implements the Agent Client Protocol method set Phoenix answers: `initialize`, `session/new`, `session/load`, `session/prompt`, `session/cancel`, `session/list`, `session/delete`, `session/fork`, `session/close`, `session/update`, `session/request_permission` and the `fs/*` pair. The wire shapes follow the protocol, not the reference implementation's internals.
- `crates/phoenix-models/src/schema.rs` adopts the reference implementation's tool-schema normalization goals — resolving `$ref`, collapsing `oneOf`/`anyOf`, dropping the keywords a provider does not understand — and reports every change it makes, so a tool that lost a constraint is visible.

Phoenix does **not** take Goose's agent loop, its provider stack, its TUI, its extension manager, its local-inference runtime, its live-voice or dictation surfaces, its scheduler, its desktop application, or its gateway. Phoenix already has its own agent loop, provider layer, terminal interface, MCP client, scheduler and self-evolution engine, and those remain authoritative.
