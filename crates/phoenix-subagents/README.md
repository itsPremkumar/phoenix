# phoenix-subagents

Phoenix's reusable subagent runtime and plugin contracts: the lifecycle service
supports creation, routing, authorization, execution, monitoring, verification,
collection, resume, cancellation and close. The standard CLI still executes
delegated children through `phoenix-agent`; it does not yet mount this runtime
with an `AgentRunner` executor or migrate the existing child-run records.

## Layout

```
src/
├── lib.rs            crate root: docs, stable ids, re-exports
├── error.rs          the error vocabulary (fail-closed, classified)
├── state.rs          the lifecycle state machine (created → … → closed)
├── budget.rs         budgets: intersection, narrowing-only, depth shrink
├── lineage.rs        parent/child/ancestry + the live-tree tracker (cascades)
├── events.rs         the lifecycle journal: EventSink + in-memory + null
├── spawn.rs          the spawn vocabulary: requests, child context, results
├── registry.rs       TypedRegistry<T>: fail-closed, plugin-safe registration
├── preset.rs         SubagentPresetProvider + the built-in panel (deep-research…)
├── role.rs           SpecialistRoleProvider + the 7 platform roles
├── planner.rs        SubagentPlanner + the deterministic KeywordPanelPlanner
├── strategy.rs       delegate / transfer / spawn / batch over the SpawnGate
├── executor.rs       the execution port + the ClosureExecutor adapter
├── store.rs          SubagentRunStore + the in-memory store (owner-scoped)
├── surreal_store.rs  the SurrealDB store (feature = "surreal")
├── verifier.rs       evidence + output-schema gates, chainable
├── recovery.rs       interrupted-run survey + requeue policy
├── config.rs         the [subagents] settings block
├── runtime.rs        SubagentRuntime: the one service that owns the lifecycle
├── tools.rs          delegate_task + list_subagents as PhoenixTool
└── plugin.rs         SubagentRuntimePlugin + per-family contribution plugins
```

## Phoenix CLI integration status

`SubagentRuntimePlugin` is a reusable lifecycle adapter, but the default
`phoenix serve` composition does not construct it. The SurrealDB server path
mounts `SurrealSubagentStorePlugin` on the already-open primary connection;
that plugin only supplies durable subagent history. Existing specialist
execution remains in `phoenix-agent::AgentRunner` and its established
`RunRepository` / conversation contracts.

Do not mount the runtime in production with a placeholder executor or silently
route existing delegation calls through it. A real bridge must map bot and
preset identity, parent run and thread lineage, model/provider routing,
cancellation, host-enforced tool policy, budgets and usage, structured output,
and run history. It must also define how `SubagentRunRecord` relates to the
existing agent run record so the same durable result is not stored twice and
older runs remain inspectable. The architecture plan records this as an
integration milestone; until then, the standalone runtime and its plugin
contributions are available to explicit embedders only.

## The lifecycle

```
created → routed → authorized → ready → running → verifying
    → completed → closed          (failed | cancelled | paused anywhere live)
    ↑______________ resumed ______|
```

Every transition is validated by the table in `state.rs` and journaled. Closing
a run seals its history: closed runs list and inspect, never execute or resume.

## Invariants

1. **Fail closed** — unknown preset/role/strategy refuses the spawn and names
   the fix.
2. **Narrowing only** — budgets and toolsets intersect; roles are focus, never
   permissions.
3. **Per-task refusal** — one refused task in a batch fails alone; siblings run.
4. **Durable before live** — the record persists before anything executes;
   recovery replays from records.
5. **Safe plugin registration** — contributions join by name, leave by
   pointer-equality; no contribution can replace a built-in.

## Usage

```rust
use phoenix_subagents::*;
use std::sync::Arc;

let runtime = SubagentRuntime::new(
    SubagentsConfig::default(),
    Arc::new(InMemorySubagentStore::new()),          // or the SurrealDB store
    Arc::new(InMemoryEventSink::new(4096)),
    Arc::new(ClosureExecutor::new("application", |ctx| { // application-supplied executor adapter
        Box::pin(async move { Ok(ChildResult::simple(&ctx.run_id, "done")) })
    })),
)?;

let handle = runtime
    .spawn(SpawnRequest::new("find the leak").as_preset("deep-research"))
    .await?;
let result = handle.collect().await?;
```

Mount it as a plugin with `SubagentRuntimePlugin::new(runtime)` and register
third-party presets/roles/strategies with the contribution plugins — the plugin
host's grant machinery, health checks and reverse-order shutdown apply as with
every Phoenix plugin.

## Durable storage

The store contract is `SubagentRunStore`; the in-memory store serves tests and
non-durable modes. The SurrealDB adapter (`feature = "surreal"`) persists
`subagent_run` records in the primary database — the same engine, namespace and
serde shapes as the rest of Phoenix, one authority per durable fact.

```toml
phoenix-subagents = { version = "*", features = ["surreal"] }
```

## Tests

```text
cargo test -p phoenix-subagents
cargo test -p phoenix-subagents --features surreal
```
