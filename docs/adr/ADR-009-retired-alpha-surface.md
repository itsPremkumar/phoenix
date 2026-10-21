# ADR-009: Retired Alpha surface and the reasons behind it

- Status: accepted
- Date: 2026-10-19
- Scope: the whole workspace

## Context

Alpha's backend is large: 2,346 source modules, ~660,000 lines of Python across 128 domain
subpackages, 83 router modules, 962 HTTP routes, 65 agent middlewares, ~140 builtin tools and
10 IM channel adapters. Porting it one-to-one would take years and would reproduce Alpha's
duplication rather than Phoenix's design.

Retirement has to be a recorded decision with a reason, not a silent omission. This ADR records
the surface that Phoenix will **not** port, and why.

## Decision

The following Alpha surface is retired. Each entry names the reason and, where a behaviour is
still wanted, where it lives instead.

| Alpha surface | Size | Reason | Replaced by |
|---|---:|---|---|
| `app/gateway/langgraph_studio.py` and the `langgraph.json` graph registry | ~2k | A vendor-specific debugger for a graph runtime Phoenix does not use. | The Phoenix browser workspace. |
| `alpha/agents/memory/backends/deermem/**` (vendored) | ~250k of files | Third-party vendored tree, not Alpha logic. | One native SQLite memory backend plus optional HTTP adapters. |
| `alpha/community/**` (search and warm pool) | 27.8k | A search subsystem, not a backend feature; it duplicates the provider layer. | A single `phoenix-search` provider trait. |
| `alpha/tui/**` (textual workbench) | 2.5k | A terminal UI. | `phoenix exec` and the browser workspace. |
| Seven memory backends (`mem0`, `mem0oss`, `honcho`, `deermem`, `fullmemory`, `openviking`, `noop`) | — | Seven backends for one use case. | One native backend behind the `MemoryBackend` trait. |
| `alpha/persistence/storekit/**` | — | A file-store substrate duplicating SQLite. | ADR-004: entities live in SQLite. |
| Fourteen `*/file.py` persistence twins | — | Two implementations per entity. | ADR-004. |
| Duplicate route mounts (`/api/commands` ×2, `/api/enterprise` ×2) | 31 routes | The same routes at two prefixes. | One canonical prefix. |
| `alpha/system1/**`, `alpha/metacognition/**` | 1.5k | Reflex and calibration layers that duplicate the context and capability layers. | Capability routing and the context engine. |
| `alpha/realtime_check`, `alpha/subagent_probe`, `app/gateway/routers/probe_*.py` | — | Development diagnostics. | `phoenix doctor`. |
| `alpha/observability` Monocle tracer | 0.3k | A vendor-specific tracer. | Kept as an optional feature, not a port target. |
| `alpha/agents/middlewares/**` (65 modules) | — | LangChain-specific. | ADR-001: a Rust-native hook contract, ported behaviour by behaviour. |
| `alpha/knowledge/lake`, `alpha/knowledge/code_index` | 1.8k | Not required by any Tier A workflow. | `phoenix-knowledge`, only if retrieval benchmarks demand it. |

## Consequences

- The port budget is spent on behaviour a user can reach. The retirement list removes roughly
  40% of Alpha's surface from the critical path.
- A retired route stays in `contracts/alpha-parity.md` with tier `retired` and a reason, so the
  parity ledger accounts for all 962 Alpha routes.
- Retirement is not a claim that the behaviour is worthless. It is a claim that Phoenix will
  provide it differently, or not at all. Where a behaviour turns out to be needed, the relevant
  row is re-opened with a note.
- Anything retired without a reason here is a defect in this ADR.
