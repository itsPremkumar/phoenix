# Core problem analysis — can we remove Boa / heavy crates?

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Date:** 2026-11-17
**Question:** deep analysis of the real cause of huge compile time, and whether
Boa or other heavy dependencies can actually be removed while keeping the working agent.

---

## 1. The real core problem (one sentence)

**`phoenix-cli` is a monolithic "everything" binary that hard-links 81 Phoenix
crates plus ~600 dependencies into one executable. There is no Cargo feature that
turns any subsystem off.** You cannot drop a heavy crate by changing a config
value — config is evaluated at *runtime*; Cargo decides what to compile at *build
time*, and every dependency in `phoenix-cli/Cargo.toml` is unconditional.

That is the core problem. Everything else (Boa, SurrealDB, the 1,523-async-fn
store) is a symptom of it.

---

## 2. Can Boa be removed? — Detailed answer

### 2.1 What the source shows
The dependency chain is:
```
phoenix-cli → phoenix-tools → phoenix-code-mode → boa_engine
phoenix-cli → phoenix-host-composition → phoenix-tools (same)
phoenix-graph-engine → phoenix-code-mode (also)
```

Source evidence:
- `phoenix-tools/src/code_mode.rs` imports `phoenix_code_mode::{execute, scan_script,
  CodeModeConfig, CodeModeMode, CallableTool, ...}` and registers `CODE_MODE_TOOL`
  as a built-in tool named `"code_mode"`.
- `phoenix-tools/src/lib.rs` calls `code_mode::spec(&code_mode)` when
  `code_mode.mode.is_enabled()`, stores `CodeModeConfig` in `ToolRegistry`,
  routes calls to `code_mode::execute`, and uses `scan_script` for policy decisions.
- `phoenix-host-composition/src/lib.rs` builds `phoenix_tools::CodeModeConfig`
  from `[code_mode]` config.
- `phoenix-cli/src/config/features.rs` reports `code_mode` feature state.
- `[code_mode] mode = "bridge"` in `phoenix.toml` — so it is **on**.

### 2.2 What this means
| Question | Answer |
|---|---|
| Can I set `[code_mode] mode = "off"` to avoid compiling Boa? | **No.** The `code_mode` tool would be hidden at runtime, but `phoenix-code-mode` and `boa_engine` are still hard compile-time dependencies of `phoenix-tools`. Cargo does not read `phoenix.toml`. |
| Can I delete `phoenix-code-mode` from the workspace? | **No.** `phoenix-tools` and `phoenix-graph-engine` would fail to compile — dozens of `use phoenix_code_mode::...` references. |
| Can I feature-gate it? | **Yes, with source changes.** That is the correct fix. |

### 2.3 What removing Boa would actually save
- `boa_engine` rlib: **37.9 MB** with `fuzz` off (56.7 MB with it on)
- plus `boa_ast`, `boa_parser`, and Boa's own dependency chain (notably `icu_*`
  crates seen compiling near Boa in build12 — Boa uses ICU for JS internationalization).
- Observed: boa_engine alone took **13+ min** in build12 (660 MB, 796 s CPU at 19:38).

That is a real, meaningful win — but only with a feature gate, not config.

---

## 3. Can the other heavy crates be removed?

| Crate | Can just remove? | Why / why not |
|---|---|---|
| `phoenix-storage-surrealdb` | **No** | `database.engine = "surreal"`; every repository goes through it. It IS the product's memory. |
| `phoenix-api` | **No** | all HTTP routes the UI calls live here |
| `phoenix-graph-engine` + vendored code | **No (hard)** | `phoenix-tools`, `phoenix-host-composition`, `phoenix-api` and `phoenix-cli` all depend on it; memory graph features use it |
| `phoenix-voice` / `phoenix-multimodal` / `phoenix-computer` | **No (hard-wired)** | `phoenix-tools/src/lib.rs` has unconditional `pub use phoenix_multimodal::*`, `pub use phoenix_computer::*`; the UI has voice/vision sections |
| `phoenix-evals`, `phoenix-harness`, `phoenix-company`, `phoenix-workforce`, `phoenix-groupchat` | **No** | `phoenix-cli/Cargo.toml` lists them unconditionally; they register plugins and API routes |
| `phoenix-diagnostics` | **YES — orphaned** | No other crate's Cargo.toml references it. It is a workspace member that nothing depends on. Removing it from `members` has **zero effect on the binary** but speeds up `--workspace` commands |
| ~~`phoenix-brain-agent`~~ | removed | deleted from the tree; it was already excluded from the workspace |

**Conclusion:** only one crate is truly orphaned, and it doesn't affect this build.

---

## 4. What can actually be done (ranked by safety × benefit)

### ✅ Safe now, no source change, small win
1. **Remove `"fuzz"` from `boa_engine`** in root `Cargo.toml:238`.
   Verified: no compiled crate uses boa's fuzz APIs. Saves ~19 MB of rlib and
   some LLVM work. **Apply after build12 finishes** (would invalidate it now).

### ✅ Safe, no source change, no build-time effect (housekeeping)
2. Remove `phoenix-diagnostics` from `members` — orphaned, zero impact.

### ✅ Safe, real workflow win (no code change)
3. Use `dev-backend.ps1 -Mode check` / `-Mode serve` for iteration. The dev profile
   has no LTO, incremental on, and recompiles only the touched crate. We already
   fixed this script for this machine (short target dir, no sccache, WMI launch).

### ⚠️ Requires source changes; the only way to genuinely shrink the binary
4. **Add Cargo features to `phoenix-cli`**:
   ```toml
   [features]
   default = ["code-mode", "voice", "computer", "graph-engine"]
   code-mode = ["phoenix-tools/code-mode"]
   voice = ["phoenix-tools/voice"]
   computer = ["phoenix-tools/computer"]
   graph-engine = ["phoenix-host-composition/graph-engine"]
   ```
   and propagate gates into `phoenix-tools`, `phoenix-host-composition`, and
   `phoenix-agent`. Then a lean build:
   ```
   cargo build --release -p phoenix-cli --no-default-features
   ```
   skips Boa, ICU, computer-vision and audio stacks. **This is a real refactor**
   touching many `pub use` lines and tool-registration paths — not something to
   do while a build is in flight or with an unproven binary.

5. **Split `compat/store.rs`** (1,523 async fns) into per-domain modules so a change
   doesn't recompile 14k lines. Also a refactor, not a deletion.

---

## 5. The honest answer to "can we remove Boa like that?"

**Not by deletion and not by config.** Boa is wired into the tool registry, the
host-composition config, the CLI feature reporter and the graph engine. Deleting
it breaks compilation in at least 4 crates. Turning it off in `phoenix.toml`
only hides the tool at runtime.

The correct answer is a **Cargo feature gate** — a medium-sized source change that
lets you build a lean binary when you don't need Code Mode. Until then, keep it.

---

## 6. What I recommend right now

1. **Change nothing while build12 is running.** Every source edit restarts it.
2. **When build12 finishes**, verify `doctor` / `serve` / `exec` first.
3. Then apply the one-line `"fuzz"` removal and rebuild if you want a small win.
4. For future development, use the dev watch loop instead of fighting the release
   build. The compile-time problem is then paid once, not on every fix.

The environment fixes (target dir, no sccache, `-j 1`, WMI, LTO off, profile
overrides) were the real solutions and are already in place — which is why this
build has 0 errors and has passed every crate that previously died.
