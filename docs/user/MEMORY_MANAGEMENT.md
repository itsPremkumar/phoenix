# Memory management

## What memory is

Agent memory is stored durably in SurrealDB and retrieved into each turn
within a byte budget. It spans short-term and long-term categories: working,
episodic, semantic, procedural and prospective tiers, with 24 concrete memory
types, 9 categories and 10 states (active, dormant, superseded, refuted,
expired, archived, candidate, uncertain, forgotten, derived).

Memory is owner-scoped: every row carries `owner_id`, and memory rows also
carry `workspace`, `agent_id` and `scope`, so agents and workspaces do not
share memory unless the scope says so.

## CLI

`phoenix memory` has 31 subcommands. The main groups:

```powershell
phoenix memory list
phoenix memory recall "query"
phoenix memory types
phoenix memory overview
phoenix memory health
phoenix memory graph
phoenix memory conflicts
phoenix memory consolidate
phoenix memory summarize
phoenix memory decay
phoenix memory dream
phoenix memory export
phoenix memory import
phoenix memory backup
phoenix memory restore
phoenix memory benchmark
phoenix memory proposals
phoenix memory pending
phoenix memory approve <id>
phoenix memory reject <id>
phoenix memory preferences
```

Run `phoenix memory --help` for the exact current surface.

## How recall works

Hybrid retrieval combines full-text (BM25), vector (HNSW) and graph-hop
association, then blends and ranks by confidence, trust and reinforcement
within a context budget. Recall traces are stored for inspection.

By default the embedder is **deterministic token hashing, not a semantic
embedding model**. For meaningful semantic recall, configure
`memory.embedding_provider` through `phoenix-models`; otherwise vector recall is
disabled or non-semantic.

## Lifecycle

- Consolidation groups repeated observations into beliefs.
- Retention policies set `expires_at`; expired rows transition to `expired`,
  are archived and eventually pruned.
- Decay reduces the weight of old memories over time.
- Archiving preserves old rows in an archive table with its own indexes.

## Storage and backup

Memory lives in `memory_item`, `memory_vector`, `memory_rel`,
`memory_recall_trace`, `memory_proposal`, `memory_conflict`,
`memory_consolidation` and typed memory tables. Use `phoenix backup` /
`phoenix restore` for the whole store (verified with a manifest), or
`phoenix memory export` / `import` for memory data.

## Configuration

See `phoenix.toml.example` `[memory]`, `[memory.cognition]`, `[letta]` and
`[letta.*]` sections, plus the scalar `memory.embedding_provider` key when you
configure a real embedder.

## Privacy

Memory is stored on your machine in your SurrealDB. Model providers only see
the context Phoenix sends with a request. Do not put secrets in memory content.

## Related documentation

- [`../architecture/MEMORY_SYSTEM.md`](../architecture/MEMORY_SYSTEM.md)
- [`../architecture/SURREALDB_ARCHITECTURE.md`](../architecture/SURREALDB_ARCHITECTURE.md)
- [`CONFIGURATION.md`](CONFIGURATION.md)
