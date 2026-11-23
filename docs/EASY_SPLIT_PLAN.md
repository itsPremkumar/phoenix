# Easy-Split Plan — Low-Coupling Modules Only

> **Status:** Ready to execute
> **Prepared:** 2026-11-23
> **Method:** scanned every crate's top-level `src/` subdirectories; ranked by line count and `crate::` reference count. Only modules with **0–3 internal references** are included — these move with a simple copy + re-export, no refactoring.

---

## 1. Already extracted (reference pattern)

| New crate | From | Lines | Status |
|---|---|---:|---|
| `phoenix-storage-artifacts` | storage-surrealdb | 786 | committed `b082594` |
| `phoenix-superagent-core` | superagent | 1,888 | committed `b082594` |
| `phoenix-memory-brain` | memory | 2,086 | committed `b082594` |
| `phoenix-api-governance` | phoenix-api | 1,919 | committed `a97cf45` |
| `phoenix-api-evolution` | phoenix-api | 2,824 | pending check |

Pattern used: copy files → new crate + workspace member → parent re-exports under the original path → originals left on disk → `cargo check` → commit.

---

## 2. Easy-split candidates (0–3 `crate::` refs)

### Tier A — zero refs (pure copy + re-export)

| # | From crate | Module | Lines | Proposed crate |
|---|---|---|---:|---|
| 1 | `phoenix-orchestrator` | `goal_engine/` | 2,081 | `phoenix-goal-engine` |
| 2 | `phoenix-bot` | `ticket_worker/` | 1,296 | `phoenix-ticket-worker` |
| 3 | `swiftide-indexing` | `transformers/` | 1,211 | `swiftide-transformers` |
| 4 | `phoenix-mcp` | `tasks/` | 1,066 | `phoenix-mcp-tasks` |
| 5 | `phoenix-sandbox` | `proxy/` | 978 | `phoenix-sandbox-proxy` |
| 6 | `phoenix-tui` | `usage_overlay/` | 903 | `phoenix-tui-usage` |
| 7 | `phoenix-graph-engine` | `codegraph/` | 847 | `phoenix-codegraph` |
| 8 | `phoenix-agent-terminal-ui` | `keybindings/` | 842 | `phoenix-tui-keybindings` |
| 9 | `phoenix-agent` | `selfheal/` | 813 | `phoenix-selfheal` |
| 10 | `phoenix-http-client` | `outbound_proxy/` | 712 | `phoenix-outbound-proxy` |
| 11 | `phoenix-tui` | `transcript/` | 705 | `phoenix-tui-transcript` |
| 12 | `phoenix-tui` | `visual_debug/` | 679 | `phoenix-tui-visual-debug` |

**Total Tier A: ~12,000 lines** across 12 clean modules.

### Tier B — 1–3 refs (small rewrite of those refs, then same pattern)

| # | From crate | Module | Lines | Refs | Notes |
|---|---|---|---:|---:|---|
| 13 | `phoenix-tui` | `palette/` | 5,474 | 3 | Largest easy win |
| 14 | `phoenix-storage-surrealdb` | `schema/` | 4,399 | 2 | One ref is a comment; one `execution_schema` const |
| 15 | `phoenix-storage-surrealdb` | `records/` | 3,395 | 2 | `MemoryRow`, `TaskRow` — move types too |
| 16 | `phoenix-agent-types` | `platform/` | 1,982 | 1 | |
| 17 | `phoenix-provider-types` | `canonical/` | 1,752 | 2 | |
| 18 | `phoenix-agent-types` | `incident/` | 1,603 | 1 | |
| 19 | `phoenix-scheduler` | `cron/` | 1,131 | 2 | |
| 20 | `phoenix-agent-terminal-ui` | `code_preview/` | 1,121 | 2 | |
| 21 | `phoenix-runtime` | `install_context/` | 853 | 1 | |
| 22 | `phoenix-utils` | `absolute_path/` | 845 | 3 | |
| 23 | `phoenix-agent-terminal-ui` | `daemon_client/` | 718 | 2 | |
| 24 | `phoenix-superagent` | `domain/` | 668 | 2 | Already copied into `phoenix-superagent-core` |
| 25 | `phoenix-superagent` | `integrations/` | 612 | 2 | |

**Total Tier B: ~26,000 lines** across 13 modules.

---

## 3. Combined impact

- Tier A + B = **~38,000 lines** moved into ~25 small crates.
- Shipped crates shrink substantially; each small crate compiles in seconds under the 5.9 GB RAM limit.
- No feature deleted; all parent paths preserved via re-exports.

---

## 4. Execution order

1. Finish verifying + commit `phoenix-api-evolution` (already prepared).
2. Tier A in listed order (largest first): goal_engine → ticket_worker → transformers → mcp-tasks → sandbox-proxy → …
3. Tier B: palette → schema → records → platform → canonical → …
4. `cargo check -p phoenix-cli --bin phoenix` after each batch of 3–4 extractions (not after each one, since checks take ~15 min on this machine).
5. Commit each batch separately.

---

## 5. Per-extraction checklist

```
[ ] copy module files into new crate/src/<module>/
[ ] add Cargo.toml with the exact external deps used by those files
[ ] add workspace member + workspace dependency
[ ] add dependency + `pub use new_crate::<module>;` in parent
[ ] rewrite any 1–3 `crate::` refs to the new source crate
[ ] cargo check -p <new crate> (fast)
[ ] commit
```

---

## 6. What is deliberately NOT in this plan

- `phoenix-api` route families `core`, `cognitive`, `execution`, `collaboration`, `integrations`, `company` — they use `router_with_extras`, `messages_with_tool_receipts`, `kv_read/write` from the parent; they need those helpers moved to `phoenix-api-kernel` first (a separate, riskier refactor).
- `phoenix-storage-surrealdb/repositories/` (710 refs), `compat/` (many refs).
- `phoenix-agent-ai/providers/`, `oauth/`.
- `phoenix-memory/cognition_engine/`, `letta/`.
- `phoenix-agent-terminal-ui` big view modules (desktop-only, zero CLI impact).

These remain in `CONTINUED_SPLIT_PLAN.md` and require the foundation-crate pattern.

---

## 7. Verification

- `cargo check -p <new crate>` after each extraction (seconds).
- `cargo check -p phoenix-cli --bin phoenix` after each batch.
- `git diff --check` before each commit.
- No file deleted; all originals stay on disk.
