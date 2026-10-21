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

## Hermes Agent

[NousResearch/hermes-agent](https://github.com/NousResearch/hermes-agent) was inspected at commit `0b10b9f8155a7ecadd8c540b87712c791b5c8ac9` (2026-10-20). Its root `LICENSE` declares MIT, copyright Nous Research; the license text is preserved at [`licenses/Hermes-Agent-MIT.txt`](licenses/Hermes-Agent-MIT.txt).

The earlier self-evolution port is recorded in [`docs/research/hermes-self-evolution-analysis.md`](docs/research/hermes-self-evolution-analysis.md) and [`docs/self-evolution-feature-parity.md`](docs/self-evolution-feature-parity.md).

The broader Hermes Agent port is planned in [`docs/HERMES_AGENT_PARITY_PROGRAM.md`](docs/HERMES_AGENT_PARITY_PROGRAM.md), with the row-by-row ledger in [`docs/HERMES_AGENT_FEATURE_MATRIX.md`](docs/HERMES_AGENT_FEATURE_MATRIX.md) and the source analysis in [`docs/research/hermes-agent-analysis.md`](docs/research/hermes-agent-analysis.md).

No Hermes source file is copied into Phoenix. Phoenix re-derives Hermes's *behavioural contracts* — the learning loop, the toolset and tool-search model, the delegation contract, the compaction contract, the provider-profile contract, the plugin-host boundary and the scheduler's at-most-once invariant — in Rust, against Phoenix's own storage, policy and approval boundaries. Hermes's Python idioms are deliberately not reproduced: its `facade + siblings` file layout is a file-size ratchet rather than an architecture, and its `ContextVar` profile scoping is replaced by an explicit `ProfileScope` value that is threaded through call sites. The upstream project remains the authority for the intended behaviour; Phoenix's own crates remain authoritative for the implementation.
