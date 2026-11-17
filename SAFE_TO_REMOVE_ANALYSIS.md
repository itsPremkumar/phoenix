# Safe-to-remove / replace analysis — Phoenix `crates/`

**Date:** 2026-11-17
**Question:** from the compile-time report, what is actually safe to remove or replace?

**Critical distinction** — two different build targets:

| Target | What it compiles | Our build12 |
|---|---|---|
| `cargo build -p phoenix-cli` | only crates in phoenix-cli's dependency graph | ✅ this is what we're running |
| `cargo check/test --workspace` | **all** workspace members | not our build |

Removing a workspace member that is not in phoenix-cli's graph speeds up
`--workspace` commands but **does nothing for our build12**. This is the single most
important fact in this document.

---

## Tier 0 — already excluded (removing saves ZERO build time)

- `crates/experimental/phoenix-brain-agent` — already in `Cargo.toml` `exclude = [...]`.
  It is **not compiled at all**, including its 51 vendored `swiftide-indexing` files
  and its 302 KB `tool_loop.rs`. Nothing to gain.

---

## Tier 1 — 52 workspace members NOT in phoenix-cli's graph

These compile only under `--workspace` / `test --workspace`, not in our binary:

```
phoenix-acp-macros*        phoenix-agent-engine       phoenix-agent-runtime
phoenix-agent-sdk          phoenix-agent-telemetry    phoenix-agent-terminal-ui
phoenix-arch-tests         phoenix-collaboration-mode-templates
phoenix-command-analysis   phoenix-context-management phoenix-core-plugin-common
phoenix-credentials        phoenix-deliverables       phoenix-diagnostics
phoenix-direct-tool-timing phoenix-download-manager   phoenix-events
phoenix-experimental-api-macros* phoenix-extensions   phoenix-file-search
phoenix-file-watcher       phoenix-gateway            phoenix-guard
phoenix-http-client        phoenix-jobs               phoenix-json-repair
phoenix-lane               phoenix-localization       phoenix-lsp
phoenix-message-history    phoenix-message-types      phoenix-notify
phoenix-otel-trace-websocket phoenix-questions        phoenix-rig-agent
phoenix-sanitization       phoenix-sdk-types          phoenix-session-format
phoenix-session-insight    phoenix-session-policy     phoenix-session-projection
phoenix-session-query      phoenix-settings           phoenix-spill
phoenix-subagent-control   phoenix-tcp-tunnel         phoenix-todo
phoenix-workflow           phoenix-workflow-js        swiftide-core
swiftide-indexing
```
`*` = proc-macro crate (different artifact type, confirmed absent from build log).

**Safe to remove from `members`?** Technically yes for the binary build, but:
- Several are referenced by other crates in the workspace (e.g. `phoenix-sdk-types`
  by agent-engine/agent-sdk; `phoenix-workflow` by workflow-js).
- Removing them from the manifest means `cargo check --workspace --all-targets`
  (a planned verification step) would no longer cover them — you'd lose bug detection.
- **Recommendation:** do NOT delete. If you want faster `--workspace` checks, create
  a separate "core" workspace or use `cargo check -p phoenix-cli` instead.

---

## Tier 2 — compiled crates that could be made optional (real build-time win, source changes required)

These ARE in phoenix-cli's graph. Removing/gating them would speed up our build,
but changes source and may remove features.

| Crate | Cost | What you'd lose | Safe? |
|---|---|---|---|
| `phoenix-code-mode` + `boa_engine` | boa rlib 56.7 MB + sub-crates | the `program` tool (batch multiple tool calls in JS). Your `[code_mode] mode = "bridge"` enables it | ⚠️ safe only if you never batch tool calls. Feature-gate, don't delete |
| `phoenix-multimodal` / `phoenix-voice` / `phoenix-computer` | moderate | image/voice/computer tools | ⚠️ feature-gate; the UI has voice controls |
| `phoenix-graph-engine` + vendored code | 51 vendored files | knowledge graph, graph memory, code intel | ⚠️ memory features depend on it |
| `phoenix-evals` / `phoenix-harness` | moderate | evaluation/harness features | ⚠️ check `doctor` and governance routes |
| `phoenix-workforce` / `phoenix-company` / `phoenix-groupchat` | moderate | bots/fleet/company OS features | ⚠️ UI has dedicated sections for these |

**Verdict:** nothing here is *completely* safe — these are real features wired into
the HTTP routes and UI. Feature-gating is the right approach, not deletion.

---

## Tier 3 — dependency features that look genuinely removable (low risk)

| Item | Current | Evidence | Risk |
|---|---|---|---|
| `boa_engine` feature `fuzz` | `Cargo.toml:238` `default-features = false, features = ["fuzz"]` | grep for fuzz-specific boa APIs found **none** in the compiled graph (only unrelated `fuzzy.rs` string-match helpers) | **LOW** — removing `"fuzz"` likely just drops fuzzing helpers; needs a compile to confirm. Would shrink LLVM work slightly |
| `surrealdb` features | `default-features = false, features = ["protocol-ws", "rustls"]` | already minimal; can't drop ws (config uses it) | none |
| `phoenix-storage-surrealdb` `opt-level = 0` | profile override (already applied) | not a removal — a mitigation | none |

---

## Tier 4 — things that are NOT removable (don't be tempted)

| Item | Why not |
|---|---|
| `compat/store.rs` (1,523 async fns) | the entire storage facade; deleting breaks every repository call |
| `phoenix-api` router merges | every route is a real API endpoint the UI calls |
| `custom_requests.rs` 211 derives | JSON-RPC types used by protocol clients |
| SurrealDB cluster | the configured database engine (`database.engine = "surreal"`) |
| `aws-lc-sys` / `ring` / `rustls` | TLS for every provider HTTP call (OpenRouter, OVH) |
| `time`, `icu_*` | date parsing / locale data used by scheduler and localization |

---

## What I actually recommend

For **your current goal** (finish build12 and run Phoenix):
- **Remove nothing.** Every deletion would invalidate the in-flight build and force
  a restart, and none of the Tier-1 removals help `cargo build -p phoenix-cli` anyway.

For **future compile-time improvement** (after the binary works):
1. `cargo check -p phoenix-cli` instead of `--workspace` for the edit loop (already
   in `dev-backend.ps1`).
2. Remove `"fuzz"` from `boa_engine` features — low risk, small win (Tier 3).
3. Split `compat/store.rs` into per-domain modules — biggest long-term win, but a
   real refactor with compile validation needed (§12 of BUILD_TIME_ANALYSIS.md).
4. Feature-gate Code Mode / Boa behind a Cargo feature, default on — lets CI/offline
   builds skip it.
5. Check in the compressed canonical catalog instead of compressing at build time.

**Do not delete source files to chase compile time** — that was never the cause of
the build failures. The environment fixes (target dir, sccache, `-j 1`, WMI, LTO off)
were the real fixes and are already applied.
