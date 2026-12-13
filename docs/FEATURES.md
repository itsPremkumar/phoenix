# Features

Status labels used here:

- **Implemented** — real code with substantial tests.
- **Partial** — real code with important gaps.
- **Experimental** — exists but unwired or thinly tested.
- **Planned** — not implemented.

The authoritative generated roll-up is [`STATUS.md`](STATUS.md); the detailed
matrix is [`FEATURE_MATRIX.md`](FEATURE_MATRIX.md).

## Agent runtime

- **Implemented**: long-running agent turns, streaming, cancellation,
  durable run states, approval parking/resume, interrupted-run recovery,
  context compaction and archiving, self-heal retries, budgets.
- **Implemented**: delegation to child agents (`delegate`, `transfer`,
  `spawn`), subagent runtime, task scheduler, superagent orchestration.
- **Partial**: goal autopilot (real but thinly tested), swarm (structures real;
  leases/messaging lightly tested), superagent delegation ladder (degrades to
  self-run by default).
- **Experimental**: fleet (thin shell), workforce councils/war room,
  context-management crate (unwired).

## Models and providers

- **Implemented**: provider catalog and router, capability enforcement,
  retries, circuit breakers, opt-in fallback, streaming, usage/cost tracking,
  OAuth flows.
- **Partial**: two provider stacks coexist; Gemini streaming missing in one
  adapter.
- Catalog: 9,049 model entries (9,023 enabled) / 260 providers.

## Memory

- **Implemented**: durable memory rows and vectors, hybrid retrieval
  (BM25 + HNSW + graph hops), recall traces, consolidation, decay, expiration,
  archiving, owner scoping, Letta layer, graph RAG (HippoRAG/PPR).
- **Partial**: semantic embeddings only when a provider is configured (the
  default is token hashing); a large amount of memory test code is not wired.

## Tools and protocols

- **Implemented**: filesystem, shell/managed processes, browser (CDP),
  code mode, apply-patch, documents, voice, multimodal, computer, web,
  MCP client + tasks, A2A subset, ACP, channels.
- **Partial/Experimental**: Phoenix Link (config-gated, untested),
  `phoenix-python` (empty), some exported-but-unmounted plugin tools.

## Interfaces

- **Implemented**: CLI (55 commands), HTTP API (1,341 unique paths),
  web UI (43 views), TUI, supervisor/service, app-server (partial methods),
  ACP server, MCP server.
- **Partial**: desktop Tauri shell (experimental), WinForms launcher
  (source without project file), downloader (stub), full agent TUI (unwired).

## Storage

- **Implemented**: external SurrealDB only, 291 tables, 116 migration versions,
  checksum ledger, backup/verify/restore with staged switch, owner-scoped
  repositories, live queries, typed errors.
- **Partial**: 140 `unavailable()` compat operations; several independent
  connection factories; many storage tests unwired.

## Proactive and scheduled work

- **Implemented**: scheduler with at-most-once dispatch, cron (IANA zones),
  automations, proactive engine with approval gates, superagent pass cycle.
- **Partial**: 32 declared trigger families but a subset is sourced; in-memory
  inbox; ticket-worker approval gap.

## Security

- **Implemented**: auth (bearer/cookie, RBAC, ownership), secret references and
  redaction, approval gates, hooks, governance e-stop, OS sandbox integration,
  output screening, supply-chain policy (`deny.toml`, `cargo audit`).
- **Partial**: in-process plugins are unsandboxed by design; external plugin
  provenance is a hash pin, not a signature; installers lack checksum checks.

## Not production-ready

The project's own status says so: 7 unverified release gates remain.
