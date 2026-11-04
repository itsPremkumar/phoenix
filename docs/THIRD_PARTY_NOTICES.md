# Third-party notices

## SurrealDB

SurrealDB is **Phoenix's primary database**. The Rust crate `surrealdb` is a direct
Cargo dependency of `crates/platform/storage/phoenix-storage-surrealdb/`, pinned to `3.3.4`. The
decision is recorded in
[`docs/adr/ADR-012-surrealdb-primary-database.md`](docs/adr/ADR-012-surrealdb-primary-database.md).

SurrealDB is licensed under the **Business Source License 1.1**, copyright SurrealDB Ltd.
2025. The licence text is retained at
[`licenses/BSL-1.1-SurrealDB.txt`](licenses/BSL-1.1-SurrealDB.txt).

The terms that matter for Phoenix:

- The **Additional Use Grant** permits use of the Licensed Work, provided it is **not
  used as a Database Service**. Phoenix is an application, not a database product: it
  uses SurrealDB as the store for its own records and does not offer database
  functionality to third parties. Phoenix therefore operates within the grant.
- The **Change Date is 2030-01-01**, on which the Licensed Work becomes available under
  the **Apache License, Version 2.0**.
- The licence applies separately to each version, and the Change Date may vary per
  version.

Phoenix pins the exact version and keeps SQLite available as the migration source and
as the store for the repositories that have not been ported yet, so a change in the
licence terms of a future version is a dependency bump rather than a rewrite.

## Harness² (google-research/harness2)

Phoenix's recursive agent harnessing subsystem (`crates/plugins/learning/phoenix-harness/`) is a Rust port of
[google-research/harness2](https://github.com/google-research/harness2), reviewed at commit
`74af406` of the Phoenix worktree's upstream clone (the upstream default branch `main`,
2026-10-21). The upstream project is Copyright 2026 Google LLC and is licensed under the
Apache License 2.0; the licence text is retained at
[`licenses/Apache-2.0-Harness2.txt`](licenses/Apache-2.0-Harness2.txt).

The port keeps the upstream **algorithm, prompts, evidence layout and leak guards** and
replaces the upstream **plumbing** with Phoenix's. The adapted material is:

- `crates/plugins/learning/phoenix-harness/src/tree.rs` adapts the editable component tree: the surface
  specification, the read/validate/write/diff/diversity logic, the skill and sub-agent
  frontmatter rules, the always-on cap, the auto-trigger rule and the script-reference check.
- `crates/plugins/learning/phoenix-harness/src/prompts.rs` adapts the stage prompts: the `propose`, `aggregate`,
  `compose_round`, `select` and `experience` prompts, both the `adapt` and the `tts` prompt
  packs, and the per-substrate surface blocks.
- `crates/plugins/learning/phoenix-harness/src/context.rs` adapts the evidence tree, the answer-key path
  tripwire and the grader-verdict tripwire.
- `crates/plugins/learning/phoenix-harness/src/ledger.rs` adapts the budget accounting, including the `R = 4k`
  and `P = 3k` identity and its duplicate-label check.
- `crates/plugins/learning/phoenix-harness/src/library.rs` adapts the per-domain experience library, its
  `INDEX.md` and the inventory line.
- `crates/plugins/learning/phoenix-harness/src/recursion.rs` adapts the parallel and sequential recursion, the
  stage retry, the tree acceptance and the diversity measurement.
- `crates/plugins/learning/phoenix-harness/src/selection.rs` adapts the blind selection, the deterministic
  anonymous-id shuffle and the reflection.
- `crates/plugins/learning/phoenix-harness/src/judge.rs` and `crates/plugins/learning/phoenix-harness/src/report.rs` adapt the
  post-selection measurement, the run namespacing, the seeded stream order and the summary.
- `crates/plugins/learning/phoenix-harness/src/proposer.rs` adapts the improving session, the audit trail and the
  content-addressed cache.

The upstream's `claude_cli` and `opencode` proposer channels, its third-party benchmark
runners (JobBench, LAB, WorkBuddy) and its on-disk trial markers are **not** ported: they are
replaced by Phoenix's model router, by a file-based benchmark adapter over the same seam, and
by SQLite. The full accounting is in [`docs/HARNESS2_PARITY.md`](docs/HARNESS2_PARITY.md).
No upstream Python source is executed by Phoenix, and the upstream repository is not a
dependency.

## Goose (Block, Inc.)

Phoenix's Code Mode runtime is adapted from [block/goose](https://github.com/block/goose),
reviewed at version `1.55.0` of the vendored reference clone:

- `crates/plugins/tools/phoenix-code-mode/src/javascript.rs` adapts the sandboxed JavaScript runtime
  from `crates/goose/src/agents/platform_extensions/javascript.rs`: the fresh Boa context
  per program, the context-wide instruction budget, the loop-iteration and recursion
  limits, the `tools.call` / `console` host surface, the JSON boundary with its depth and
  item limits, the dedicated worker thread with its semaphore-bounded concurrency, the
  cancellation drain, and the bounded output buffer.
- The upstream `code_execution.rs` platform extension — its three operations, its
  catalogue, its instruction text and its callback contract — was read as the reference
  design. Phoenix's own implementation is in `crates/plugins/tools/phoenix-tools/src/code_mode.rs` and
  is not a copy: it dispatches inner calls through Phoenix's `ToolRegistry::invoke`, keeps
  Phoenix's approval semantics, and adds the static read of a program and the
  name-scoped approval that the upstream does not have.

The upstream is Copyright 2026 Block, Inc. and is licensed under the Apache License 2.0;
the licence text is retained at
[`licenses/Apache-2.0-Goose.txt`](licenses/Apache-2.0-Goose.txt). The adaptation is
marked in the source file's header. Phoenix adds no Goose Cargo dependency; the only new
third-party dependency is [`boa_engine`](https://crates.io/crates/boa_engine), which is
itself licensed under the Apache License 2.0.

## Swarms-RS

Phoenix's orchestration integration adapts source behavior from [The-Swarm-Corporation/swarms-rs](https://github.com/The-Swarm-Corporation/swarms-rs), reviewed at commit `ee1e74cb6e2c94775db88dddb311f2235e3fe9e3`:

- `crates/plugins/delegation/phoenix-orchestrator/src/flow.rs` adapts the stage/group grammar and flow validation from `swarms-rs/src/structs/rearrange.rs`, and bounded graph inspection (roots, paths, topological layers, and DOT output) from `swarms-rs/src/structs/graph_workflow.rs`.
- `crates/plugins/delegation/phoenix-orchestrator/src/lib.rs` passes bounded prerequisite results into dependent tasks, adapting the sequential output handoff in `swarms-rs/src/structs/sequential_workflow.rs`.
- `crates/plugins/agents/phoenix-agent/src/lib.rs` adapts the distinct delegate/transfer semantics and unique model-tool naming from `swarms-rs/src/agent/delegation.rs`. Phoenix executes specialists as bounded, parent-linked runs through its existing `AgentRunner` rather than upstream's in-memory agent trait objects.
- Phoenix's `JoinSet` scheduler, conditional DAG routing, bot/swarm persistence, and bounded swarm outcome report cover the relevant concurrent, graph, batch, and result-collection patterns from `structs/concurrent_workflow.rs`, `structs/graph_workflow.rs`, `structs/execute_agent_batch.rs`, and `structs/swarms_router.rs`. Those Phoenix-owned implementations predate or are adapted independently of this source integration.

Copyright (c) The Swarm Corporation. The upstream repository contains an Apache License 2.0 text and the `swarms-rs` package manifest declares `Apache-2.0`; the README's License section also says MIT. Because those statements conflict, Phoenix retains the upstream Apache-2.0 license text at [`licenses/Apache-2.0-Swarms-RS.txt`](licenses/Apache-2.0-Swarms-RS.txt) and preserves attribution pending clarification from upstream. Adaptations are marked in source comments. Phoenix adds no Swarms-RS Cargo dependency and does not copy the upstream provider, tool/MCP, memory, persistence, or alternate agent-loop stack; Phoenix's corresponding crates remain authoritative.

The route-aware workflow graph analysis in `crates/plugins/delegation/phoenix-orchestrator/src/graph.rs`, the write-ahead tool invocation ledger in `crates/phoenix-storage/src/tool_ledger.rs`, and the routing decision telemetry in `crates/phoenix-storage/src/routing.rs` are Phoenix-authored. They implement the same problems the upstream graph and router modules address, using Phoenix's own persisted task, run and route tables; no upstream file was copied into them.

## Prime Agent

Prime Agent (`PrimeIntellect-ai/prime-agent`) was inspected at `main`, commit `7cbffa77b38facd7c87277fa3c82bcadbe816880` (2026-10-19). Its root `LICENSE` and workspace metadata declare MIT, copyright Prime Intellect Ltd. 2025–2026; the license is preserved at [`licenses/Prime-Agent-MIT.txt`](licenses/Prime-Agent-MIT.txt).

No Prime source file is copied into Phoenix. The bounded recursive delegation configuration in `crates/kernel/phoenix-config/src/lib.rs` and its use by `crates/plugins/agents/phoenix-agent/src/lib.rs` is Phoenix-authored and retains Phoenix's durable child-run, cancellation, policy, and shared-concurrency behavior. The source inventory and compatibility decisions are in [`docs/research/prime-agent-rust-analysis.md`](docs/research/prime-agent-rust-analysis.md) and [`docs/research/prime-agent-integration-matrix.md`](docs/research/prime-agent-integration-matrix.md). Prime's Rust application includes a Python kernel runtime; neither that code nor its wire protocol is redistributed by this change.

## Terax AI

Terax AI (`crynta/terax-ai`) was reviewed at commit `5502f826a6476556182ddbe1466ec2ba94c0fd47` (2026-10-19). The repository declares Apache-2.0 in `src-tauri/Cargo.toml` and ships the Apache License 2.0 text; that text is retained at [`licenses/Apache-2.0-Terax-AI.txt`](licenses/Apache-2.0-Terax-AI.txt).

Phoenix adapts five narrowly scoped backend mechanisms, rewritten for Phoenix's types, error model, and sandbox boundaries:

- `crates/plugins/tools/phoenix-unified-exec/src/process.rs` adapts the Windows kill-on-close job object in `src-tauri/src/modules/proc/job.rs` and adds Unix process-group termination. Phoenix attaches containment to both pipe and PTY sessions, treats a refused job assignment as a logged fallback, and keeps `ProcessTree::drop` inert on Unix because there is no equivalent kernel object.
- `crates/plugins/tools/phoenix-unified-exec/src/capture.rs` adapts the bounded concurrent draining and process-tree cleanup in `src-tauri/src/modules/proc/capture.rs`. Phoenix uses a 750 ms normal-exit drain grace, a 500 ms killed drain grace, per-stream byte caps, and partial output on timeout; the tool-facing structured result is unchanged apart from the added `truncated` field on timeout.
- `crates/plugins/tools/phoenix-unified-exec/src/lib.rs` adapts PTY resize and size readback from `src-tauri/src/modules/pty/session.rs`. Phoenix exposes them through `SessionManager::resize` and `SessionManager::pty_size` with `NotTty` and `Resize` errors.
- `crates/platform/security/phoenix-security/src/path.rs` adapts the same-directory temporary-file and rename pattern of `write_atomic` in `src-tauri/src/modules/fs/file.rs`. Phoenix keeps its existing path-jail checks, adds `sync_all`, preserves the replaced file's permissions, and rejects symlinks and multiply-linked targets before writing.
- `crates/platform/security/phoenix-security/src/fs_ops.rs` adapts the recursive copy and no-clobber intent of `src-tauri/src/modules/fs/copy.rs` into a capability-handle walk with depth, entry and byte bounds. Phoenix creates each entry with `create_new`/`create_dir`, removes a partial destination on failure, and refuses symbolic links and hard-linked files instead of recreating links. The numeric-aware ordering in `crates/platform/security/phoenix-security/src/path.rs` comes from `src-tauri/src/modules/fs/tree.rs`.

Phoenix adds no Terax Cargo dependency, does not link its Tauri application or IPC layer, and does not copy its terminal UI, control server, agent sessions, workspace/history registry, LSP/git/search modules, keyring storage, or window-presentation code. The source-to-Phoenix mapping, rejected components, behavior changes, and verification evidence are recorded in [`docs/TERAX_INTEGRATION_PLAN.md`](docs/TERAX_INTEGRATION_PLAN.md).

## Rig (research only)

Rig (`0xPlaygrounds/rig`) was reviewed for architecture at commit `a9b6ff9b989d605c978e3dceb1e5dbfc8022503c` (workspace version `0.45.0`, 2026-10-19). It is MIT-licensed, copyright Playgrounds Analytics Inc.

No Rig source file is copied into Phoenix and no Rig crate is a Cargo dependency. Rig's catalog/capability checks, retryability and `retry-after` handling, explicit fallback, agent hooks and structured-output contract informed the Phoenix-native design recorded in [`docs/research/rig/`](docs/research/rig/). The implementation was written against Phoenix's own types, configuration, policy, approvals, storage and event model. The license review, dependency audit and file-level provenance are in [`docs/research/rig/RIG_REUSE_AND_LICENSE.md`](docs/research/rig/RIG_REUSE_AND_LICENSE.md).

## Goose

Goose (`block/goose`) was reviewed at commit `7143dddf732be1b259f2fde83f225b44d10caf71` (2026-10-21). The repository ships the Apache License 2.0 text; that text is retained at [`licenses/Apache-2.0-Goose.txt`](licenses/Apache-2.0-Goose.txt).

**No Goose source file is copied into Phoenix, and no Goose crate is a Cargo dependency.** Phoenix's implementations are written against Phoenix's own types, configuration, policy, storage and event model. What Phoenix took from Goose is the *shape of the problem* — the recipe format, the Agent Client Protocol's method set, and the cross-provider tool-schema normalization — and the design record of that review is in [`docs/GOOSE_PARITY_PROGRAM.md`](docs/GOOSE_PARITY_PROGRAM.md).

The adaptations, all rewritten for Phoenix's boundaries:

- `crates/plugins/scheduling/phoenix-recipes/src/manifest.rs` adopts Goose's recipe schema — the same top-level keys, the same parameter requirements and input types, the same retry and success-check model — so a recipe written for the reference implementation loads here unchanged. Phoenix adds the `tools`, `agents`, `outputs` and `steps` keys, accepts `goose_provider`/`goose_model` as aliases, and reports unknown keys as warnings rather than failing.
- `crates/plugins/scheduling/phoenix-recipes/src/validate.rs` adopts the reference implementation's validation rules (the parameter count and size limits, the file-parameter-without-default rule, the optional-parameter-needs-default rule, the declared-versus-referenced parameter checks) and adds Phoenix's own rules for the keys it introduces.
- `crates/plugins/scheduling/phoenix-recipes/src/template.rs` implements a small, safe template engine rather than embedding a general-purpose template language: `{{ parameter }}`, conditionals, loops and a directory-sandboxed `{% include %}`, with an undefined variable as an error rather than an empty string.
- `crates/plugins/scheduling/phoenix-recipes/src/plan.rs` compiles a recipe into Phoenix's own plan-graph shape (`{"nodes": …, "edges": …}`), which the existing workflow engine already executes.
- `crates/plugins/protocols/phoenix-acp/` implements the Agent Client Protocol method set Phoenix answers: `initialize`, `session/new`, `session/load`, `session/prompt`, `session/cancel`, `session/list`, `session/delete`, `session/fork`, `session/close`, `session/update`, `session/request_permission` and the `fs/*` pair. The wire shapes follow the protocol, not the reference implementation's internals.
- `crates/plugins/models/phoenix-models/src/schema.rs` adopts the reference implementation's tool-schema normalization goals — resolving `$ref`, collapsing `oneOf`/`anyOf`, dropping the keywords a provider does not understand — and reports every change it makes, so a tool that lost a constraint is visible.

Phoenix does **not** take Goose's agent loop, its provider stack, its TUI, its extension manager, its local-inference runtime, its live-voice or dictation surfaces, its scheduler, its desktop application, or its gateway. Phoenix already has its own agent loop, provider layer, terminal interface, MCP client, scheduler and self-evolution engine, and those remain authoritative.
## Hermes Agent

[NousResearch/hermes-agent](https://github.com/NousResearch/hermes-agent) was inspected at commit `0b10b9f8155a7ecadd8c540b87712c791b5c8ac9` (2026-10-20). Its root `LICENSE` declares MIT, copyright Nous Research; the license text is preserved at [`licenses/Hermes-Agent-MIT.txt`](licenses/Hermes-Agent-MIT.txt).

The earlier self-evolution port is recorded in [`docs/research/hermes-self-evolution-analysis.md`](docs/research/hermes-self-evolution-analysis.md) and [`docs/self-evolution-feature-parity.md`](docs/self-evolution-feature-parity.md).

The broader Hermes Agent port is planned in [`docs/HERMES_AGENT_PARITY_PROGRAM.md`](docs/HERMES_AGENT_PARITY_PROGRAM.md), with the row-by-row ledger in [`docs/HERMES_AGENT_FEATURE_MATRIX.md`](docs/HERMES_AGENT_FEATURE_MATRIX.md) and the source analysis in [`docs/research/hermes-agent-analysis.md`](docs/research/hermes-agent-analysis.md).

No Hermes source file is copied into Phoenix. Phoenix re-derives Hermes's *behavioural contracts* — the learning loop, the toolset and tool-search model, the delegation contract, the compaction contract, the provider-profile contract, the plugin-host boundary and the scheduler's at-most-once invariant — in Rust, against Phoenix's own storage, policy and approval boundaries. Hermes's Python idioms are deliberately not reproduced: its `facade + siblings` file layout is a file-size ratchet rather than an architecture, and its `ContextVar` profile scoping is replaced by an explicit `ProfileScope` value that is threaded through call sites. The upstream project remains the authority for the intended behaviour; Phoenix's own crates remain authoritative for the implementation.

### Hermes Agent v0.22.5 window (delegation v3, MCP metering, URL policy)

The follow-up port window was inspected at commit `cb757fac59` (`v0.22.5+canary.20261023T070057Z`, cloned to the gitignored `hermes-reference/`). The same rules apply: no Python source is copied; the ported contracts are re-derived in Rust under the same MIT attribution. Ported in this window — delegation v3 (`agent/delegation_provider.py`, `agent/delegation_registry.py`, `agent/delegation_backends.py`, `tools/delegate_tool_routes.py`, `tools/delegate_tool_tuning.py` → `crates/plugins/agents/phoenix-agent/src/delegation.rs`), MCP per-tool costs and spend limits (`tools/mcp_tool_costs.py` → `crates/plugins/tools/phoenix-mcp/src/costs.rs`), MCP progress relay (`agent/tool_progress_relay.py` → `crates/plugins/agents/phoenix-agent/src/tool_progress.rs`), the browser URL policy (`tools/browser_url_policy.py` → `crates/plugins/tools/phoenix-tools/src/url_policy.rs`), usage-window gauges (`agent/usage_gauges.py` → `crates/plugins/models/phoenix-models/src/gauges.rs`) and the token memo (`agent/model_metadata_token_memo.py` → `crates/plugins/models/phoenix-models/src/memo.rs`). The row-by-row ledger with exclusions is [`docs/HERMES_V022_DELTA.md`](docs/HERMES_V022_DELTA.md).
