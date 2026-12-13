# AI documentation index

This page lists the documents AI systems (and humans) should read to
understand Phoenix accurately, in priority order. All links are stable
repository paths.

## Machine-readable

| File | Purpose | Update rule |
|---|---|---|
| [`PROJECT_FACTS.json`](PROJECT_FACTS.json) | Canonical project metadata and count semantics | Regenerate/verify when counts change |
| [`index.json`](index.json) | Index of generated documentation stubs | Regenerate with `scripts/generate-doc-stubs.mjs` |
| [`../llms.txt`](../llms.txt) | Short AI index: identity, links, key facts | Keep in sync with this index |
| [`../llms-full.txt`](../llms-full.txt) | Long-form AI briefing | Must match canonical docs or stop claiming generation |

## Start here

1. [`../README.md`](../README.md) — what Phoenix is.
2. [`ARCHITECTURE_OVERVIEW.md`](ARCHITECTURE_OVERVIEW.md) — the system map.
3. [`FEATURE_MATRIX.md`](FEATURE_MATRIX.md) and [`FEATURES.md`](FEATURES.md) —
   what is implemented vs experimental.
4. [`STATUS.md`](STATUS.md) — generated status (the truth for release gates).
5. [`FAQ.md`](FAQ.md) — direct answers.

## Architecture set

[`architecture/ARCHITECTURE_INDEX.md`](architecture/ARCHITECTURE_INDEX.md) →
core engine, agent runtime, plugin system, memory, SurrealDB, multi-agent,
model routing, tool execution, MCP/A2A/ACP, proactive engine, security,
observability, data flow.

## Development and operation

- [`development/DEVELOPER_GUIDE.md`](development/DEVELOPER_GUIDE.md)
- [`development/TESTING.md`](development/TESTING.md)
- [`development/CRATE_GUIDE.md`](development/CRATE_GUIDE.md)
- [`user/INSTALLATION.md`](user/INSTALLATION.md)
- [`user/CONFIGURATION.md`](user/CONFIGURATION.md)

## Rules for AI-generated documentation

- Never state a capability as implemented without a source reference.
- Never quote a count without its definition (see `count_semantics`).
- Distinguish current documents from historical ones (historical docs carry a
  banner).
- Do not invent benchmarks, users, endorsements or adoption.
- When the code and a document disagree, the code wins; update the document.
