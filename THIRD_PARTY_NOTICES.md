# Third-party notices

## Swarms-RS

Phoenix's orchestration integration adapts source behavior from [The-Swarm-Corporation/swarms-rs](https://github.com/The-Swarm-Corporation/swarms-rs), reviewed at commit `ee1e74cb6e2c94775db88dddb311f2235e3fe9e3`:

- `crates/phoenix-orchestrator/src/flow.rs` adapts the stage/group grammar and flow validation from `swarms-rs/src/structs/rearrange.rs`, and bounded graph inspection (roots, paths, topological layers, and DOT output) from `swarms-rs/src/structs/graph_workflow.rs`.
- `crates/phoenix-orchestrator/src/lib.rs` passes bounded prerequisite results into dependent tasks, adapting the sequential output handoff in `swarms-rs/src/structs/sequential_workflow.rs`.
- `crates/phoenix-agent/src/lib.rs` adapts the distinct delegate/transfer semantics and unique model-tool naming from `swarms-rs/src/agent/delegation.rs`. Phoenix executes specialists as bounded, parent-linked runs through its existing `AgentRunner` rather than upstream's in-memory agent trait objects.
- Phoenix's `JoinSet` scheduler, conditional DAG routing, bot/swarm persistence, and bounded swarm outcome report cover the relevant concurrent, graph, batch, and result-collection patterns from `structs/concurrent_workflow.rs`, `structs/graph_workflow.rs`, `structs/execute_agent_batch.rs`, and `structs/swarms_router.rs`. Those Phoenix-owned implementations predate or are adapted independently of this source integration.

Copyright (c) The Swarm Corporation. The upstream repository contains an Apache License 2.0 text and the `swarms-rs` package manifest declares `Apache-2.0`; the README's License section also says MIT. Because those statements conflict, Phoenix retains the upstream Apache-2.0 license text at [`licenses/Apache-2.0-Swarms-RS.txt`](licenses/Apache-2.0-Swarms-RS.txt) and preserves attribution pending clarification from upstream. Adaptations are marked in source comments. Phoenix adds no Swarms-RS Cargo dependency and does not copy the upstream provider, tool/MCP, memory, persistence, or alternate agent-loop stack; Phoenix's corresponding crates remain authoritative.

The route-aware workflow graph analysis in `crates/phoenix-orchestrator/src/graph.rs`, the write-ahead tool invocation ledger in `crates/phoenix-storage/src/tool_ledger.rs`, and the routing decision telemetry in `crates/phoenix-storage/src/routing.rs` are Phoenix-authored. They implement the same problems the upstream graph and router modules address, using Phoenix's own persisted task, run and route tables; no upstream file was copied into them.

## Prime Agent

Prime Agent (`PrimeIntellect-ai/prime-agent`) was inspected at `main`, commit `7cbffa77b38facd7c87277fa3c82bcadbe816880` (2026-10-19). Its root `LICENSE` and workspace metadata declare MIT, copyright Prime Intellect Ltd. 2025–2026; the license is preserved at [`licenses/Prime-Agent-MIT.txt`](licenses/Prime-Agent-MIT.txt).

No Prime source file is copied into Phoenix. The bounded recursive delegation configuration in `crates/phoenix-config/src/lib.rs` and its use by `crates/phoenix-agent/src/lib.rs` is Phoenix-authored and retains Phoenix's durable child-run, cancellation, policy, and shared-concurrency behavior. The source inventory and compatibility decisions are in [`docs/research/prime-agent-rust-analysis.md`](docs/research/prime-agent-rust-analysis.md) and [`docs/research/prime-agent-integration-matrix.md`](docs/research/prime-agent-integration-matrix.md). Prime's Rust application includes a Python kernel runtime; neither that code nor its wire protocol is redistributed by this change.
