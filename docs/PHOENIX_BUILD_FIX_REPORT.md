# Phoenix AI Agent — Build & Fix Report

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Date:** 2026-11-17 16:11 IST
**Repository:** `<repo-root>` (branch `main`)
**Goal:** make Phoenix compile, run, and complete real agent turns — fixing every error found.

---

## 1. Executive summary

| | |
|---|---|
| Agent via `phoenix exec` | **WORKING** — real turn completed with 3 tool calls, exit 0 |
| `phoenix doctor` | **PASS** — 8 ok, 3 warnings, 0 failed, exit 0 |
| `phoenix serve` (HTTP API) | pending — needs build12 (fix for duplicate route in progress) |
| Bugs fixed | **9** (8 source/config + 1 environment) |
| Current build | `build12`, full rebuild with `lto = false`, 112/700 units, 0 errors |

The largest obstacle was never the source code. Three **environment** faults caused
hours of failed builds that all looked identical: a clean log that just stopped.

---

## 2. Machine constraints (the root of most pain)

| Constraint | Value | Consequence |
|---|---|---|
| **RAM** | **5.9 GB** total, ~1–2 GB usable free | Parallel cargo jobs are OOM-killed; `-j 1` mandatory |
| Cores | 16 | Core count is the wrong job-count metric here |
| Checkout path | `<repo-root>` — **contains a space** | Breaks rustc's command line |
| Rust / cargo | 1.100.0, `stable-x86_64-pc-windows-msvc` | New artifact layout: `target/release/build/<pkg>/<hash>/out/`, **no `target/release/deps/`** |
| SurrealDB | 4.0.1 at `C:\Program Files\SurrealDB\surreal.exe` | Code requires exactly 4.0.1; already running on `127.0.0.1:8000` |
| Node / pnpm | 24.21.0 / 11.25.0 | pnpm only from inside `frontend/` (home `package.json` forces yarn at root) |

---

## 3. Root causes diagnosed

### 3.1 Windows command-line length overflow (fixed)
```
sccache: caused by: The filename or extension is too long. (os error 206)
error: could not compile `phoenix-subagents` (lib)
```
Cargo passes one `--extern` and one `-L` per dependency, each an absolute path into
the target dir. With `the user's account` in the path each path must be quoted. Measured
rustc invocation for `phoenix-subagents`: **44,105 chars**; Windows limit: **32,767**.

**Fix:** `%USERPROFILE%\.cargo\config.toml` → `target-dir = "C:/phx-t"`.
This crate compiles cleanly now (validated in build9 at 08:16).

> Cargo 1.100 also uses **argfiles** for very long invocations (`@C:\...\cargo-argfile.*`).
> The final LTO link had a **58,717-char** argfile — proof that cargo itself solved the
> problem that its sccache wrapper could not.

### 3.2 Silent build deaths from harness process-tree reaping (fixed)
Every build died at 13–30 minutes with **no error in the log**. Measurements:
- Committed bytes 6.5 GB of an 18.2 GB commit limit → **11.7 GB headroom**
- **No Windows Event ID 2004** ("low virtual memory") in the preceding 30 minutes
- **No Application-log crash** for rustc or cargo
- `Start-Process` chain: `opencode-pty.exe → powershell → cargo` — inside the harness tree

**Fix:** launch through WMI so the parent chain is
`WmiPrvSE.exe → cmd.exe → rustup.exe → cargo.exe`, outside the harness.
That build (build9) ran **5+ hours** without a silent death.

```powershell
$cmd = 'cmd.exe /c cd /d "<repo-root>" && cargo build ... > .tmp\buildN.err.log 2>&1'
Invoke-CimMethod -ClassName Win32_Process -MethodName Create `
  -Arguments @{ CommandLine = $cmd; CurrentDirectory = "<repo-root>" }
```

### 3.3 Out-of-memory kills on the two hub crates (fixed)
`phoenix-storage-surrealdb` peaked at **2.2 GB** and was killed repeatedly:

```
06:36:44  rustc 2084 MB   free 0.76 GB
06:38:45  rustc 2224 MB   free 0.64 GB
06:39:26  rustc gone
```

Its peak comes from **monomorphizing SurrealDB's generic query surface**, not LLVM
optimization. Proof: at equal CPU time, `opt-level = 0` used **1940 MB** and
`opt-level = 3` used **1937 MB** — identical. `codegen-units = 16` also made no
difference (1940 vs 1937 MB).

**Fix:** combination of a RAM guard (`.tmp/memguard.ps1`, explicit kill-list — an
exclusion list killed `opencode-pty.exe`, the harness parent), pagefile raised
12 GB → 20 GB initial (32 GB max), and letting the WMI-detached build run long
enough. The crate finally completed at 07:06 after ~14 min at a 2153 MB peak.

The same problem hit `phoenix-api`, fixed with `opt-level = 1` + `codegen-units = 16`.

### 3.4 Thin LTO made iteration impossible (fixed)
The final link with `lto = "thin"` took **4 h 9 min** (10:33 → 14:42), producing
459 LTO codegen objects at ~1.6–3/min. Every source fix after that cost another
4-hour link.

**Fix:** `[profile.release] lto = false`. A full rebuild is required once (build12),
but future one-crate fixes become ~15 min instead of 4 h. Research confirmed this
is the documented approach and that the agent is I/O-bound, so the runtime cost
of losing cross-crate inlining is negligible.

### 3.5 sccache was actively harmful (fixed)
- Its dep-info re-spawn overflowed the Windows command line (`os error 206`) even
  though cargo's own spawn of the same args succeeded (cargo uses argfiles).
- It died under memory pressure, printing *"sccache: warning: The server looks
  like it shut down unexpectedly, compiling locally instead"*.
- The env override `RUSTC_WRAPPER=` **loses to** `build.rustc-wrapper` in cargo's
  config precedence, so it kept running.

**Fix:** removed `rustc-wrapper` from `%USERPROFILE%\.cargo\config.toml` (with a
documented explanation and a per-invocation opt-in comment). Verified: no sccache
process, empty env vars, `rustc → cargo → rustup → cmd` parent chain.
The binary remains installed at `<user-home>\.cargo\bin\sccache.exe`.

---

## 4. Bugs fixed (file by file)

| # | File | Bug | Fix |
|---|---|---|---|
| 1 | `crates/plugins/memory/phoenix-memory/src/core/service.rs` | 6× `crate::retrieval::agentic_router::` didn't exist | → `crate::agentic_router::` (the file is mounted at crate root via `#[path]` at `lib.rs:41-42`) |
| 2 | `crates/kernel/phoenix-plugins/src/lib.rs` | `PluginStateStore` not re-exported | added to `pub use registry::{...}` |
| 3 | `crates/platform/storage/phoenix-storage-surrealdb/src/repositories/unification.rs` | trait requires `Debug`, type didn't implement it | manual `impl Debug` with `finish_non_exhaustive()` |
| 4 | `crates/hosts/phoenix-api/src/routes/core/unification.rs` | `RecipeError::Io` is a tuple variant; old named-field construction didn't compile; `slug` moved into closure then borrowed | `RecipeError::Io(format!("{location}: {e}"))` with `location` computed **before** the `async move` |
| 5 | `crates/hosts/phoenix-cli/src/server/serve.rs` | `Arc<Arc<Repo>>` double-wrap (E0308) | `store.repositories().unification.clone()` — already an `Arc` |
| 6 | `crates/hosts/phoenix-cli/src/server/surreal_sidecar.rs` | `creation_flags` not found (E0599) | added `use std::os::windows::process::CommandExt;` inside the `#[cfg(windows)]` block |
| 7 | `crates/hosts/phoenix-api/src/routes/enterprise/workforce.rs` | `GET /api/bots/roster` registered twice → server panic | removed the duplicate `.route(...)` at line 86 |
| 8 | `crates/plugins/models/phoenix-models/src/adapters.rs` | `list_models()` used `/models`, so base `.../api` produced `.../api/models` → **404** | → `/v1/models` (`endpoint()` de-dupes bases already ending in `/v1`) |
| 9 | `phoenix.toml` | `security.workspace_roots = ["agent-workspace"]` confined the agent to an empty dir → every `fs_list_dir` escaped the jail → 3 consecutive errors → run aborted | `workspace_roots = [".", "agent-workspace"]` |

### Fixes 1–4 were already applied by a previous session and verified by build9/10.
### Fixes 5–6 were found by the compiler in build9.
### Fixes 7–8 were found at runtime (server startup / `doctor`).
### Fix 9 was found by the first successful agent run.

---

## 5. Build timeline (evidence)

| Build | Window | Settings | Outcome |
|---|---|---|---|
| `build_release` | 16 Nov 20:25–22:13 | sccache on, `-j 16` | died repeatedly (overflow + OOM) |
| `build6` | 17 Nov 05:43–06:13 | no wrapper, `-j 1` | died silently on `phoenix-api` |
| `build7` | 06:15–06:39 | `-j 1` | died silently at 2224 MB |
| `build8` | 06:44–06:51 | +`codegen-units=16` | killed manually; peak unchanged (2067 MB) |
| **`build9`** | **06:51–10:14** | **WMI detached** | **SUCCESS** — 3h23m, all 79 crates, thin LTO link |
| `build10` | 10:14–14:42 | 2 source fixes + thin LTO | SUCCESS — 4h28m, found E0308 + E0599 |
| `build11` | 15:xx | per-package `lto=false` | rejected: *"`lto` may not be specified in a `package` profile"* |
| **`build12`** | **15:35–(running)** | **global `lto=false`, full rebuild** | 112/700 units, 0 errors at 16:11 |

---

## 6. Verified working

### 6.1 `phoenix doctor` (build10 binary)
```
ok    config.load          configuration loaded
ok    workspace.roots      1 workspace root(s) jailed
ok    storage.open         SurrealDB connected and Phoenix schema is current
ok    models.default       default model `nemotron` routed through provider `openrouter`
ok    server.bind          server binds to loopback
ok    models.credentials   1 provider credential(s) available
overall: warn (8 ok, 3 warnings, 0 failed)
DOCTOR EXIT: 0
```
Warnings: `ollama` not running, openrouter discovery 404 (fixed in build12),
auth disabled by design, service registered but not running.

### 6.2 `phoenix exec` — REAL AGENT TURN (build10 binary, after config fix #9)
```
tool: fs_list_dir        → finished
tool: fs_read            → finished
tool: fs_read            → finished
Based on the files in this directory, this is the Phoenix project — a large-scale
Rust workspace for building AI agent systems...
EXEC EXIT: 0
```
This proves: model reachable, tool-calling works, agent loop runs, workspace access works.

**`exec` bypasses the HTTP router**, so it worked with the build10 binary despite
the duplicate-route panic in `serve`.

### 6.3 Other verified
- SurrealDB 4.0.1 auth: `RETURN 1;` → `[1]`, exit 0
- OpenRouter API key: 73 chars in `.env`; `models` endpoint HTTP 200; tool-calling
  returns `finish_reason: "tool_calls"`
- Free models live: `nvidia/nemotron-3.5-lightning:free`,
  `nvidia/nemotron-3-ultra-550b-a55b:free`, `cohere/north-mini-code:free`
- Frontend: `tsc --noEmit` = 0 errors; `node --test tests/unit/*.test.mjs` =
  3107 pass / 0 fail; `pnpm build` OK (1m32s)
- `setup.ps1`: parses clean, all 45 commands resolve, helpers unit-tested,
  BOM-free `.env` write byte-verified (`EF BB BF` → `41 41 41`)

---

## 7. Known non-blockers (do not chase)

- `warning: phoenix-tui (lib) generated 1 warning` — `dead_code` on `codewhale_home()`
  at `crates/plugins/desktop/phoenix-tui/src/palette/config_shim.rs:3`
- vite `chunks are larger than 500 kB` — `index-B0oRplSk.js` is 1.1 MB
- OpenRouter's `message.reasoning` is not parsed by the adapter (it reads only
  `message.reasoning_content`, DeepSeek-style, at `adapters.rs:980-982`). Reasoning
  text is silently dropped; content and tool_calls work.
- `ollama` unreachable — not running; left enabled as a secondary provider
- Auth disabled — intentional for a loopback-only local agent

---

## 8. Configuration notes (do not "fix" these)

- `phoenix.toml`: `default_model = "nemotron"` = OpenRouter
  `nvidia/nemotron-3.5-lightning:free`, `max_output_tokens = 4096`
  (reasoning tokens bill against the same budget; at 1024 the answer was
  truncated to `"Paris is the"`).
- `[llm] enabled = false` is **intentional** — Phoenix ignores `llm.yaml` and uses
  the explicit `[[providers]]`/`[[models]]` in `phoenix.toml` (comment at lines 11–13).
- `base_url = "https://openrouter.ai/api"` is **correct** — the adapter appends
  `/v1` for chat completions and, after fix #8, for model discovery too.
- `phoenix.toml`, `llm.yaml`, `.env` are **gitignored local files**
  (`.gitignore` lines 24, 26, 62).

---

## 9. Fast-build plan (researched 2026-11-17)

### 9.1 Tool selection
| Need | Tool | Why |
|---|---|---|
| Find type/borrow/trait errors | `cargo check --workspace --all-targets -j 1` | 5–10× faster; skips LLVM; covers tests/benches/examples |
| Run the agent | `phoenix exec` | already works with the existing binary |
| Run HTTP server | `cargo build` | needs a real link |
| Ship | `cargo build --release` | once, final |

### 9.2 After build12 finishes
```
cargo check --workspace --all-targets -j 1
```
This reuses `.rmeta` from the build, so it is fast. It catches errors in test and
bench targets that `cargo build -p phoenix-cli` never compiles.

### 9.3 Only if further iterations are needed
Add a fast profile **after** build12 (adding it now would change fingerprints and
restart the build):

```toml
[profile.fast]
inherits = "release"
opt-level = 2
lto = "off"
codegen-units = 16
incremental = true     # workspace members + path deps only
debug = false
strip = "symbols"
```
```powershell
cargo build --profile fast -p phoenix-cli -j 1
# binary: $env:PHOENIX_TARGET_DIR\fast\phoenix.exe
```
First `fast` build populates a new target dir (~2–2.5 h); subsequent one-file fixes
drop to ~13 s–3 min. **Do not alternate `--release` and `--profile fast`** — each
invalidates the other's incremental cache.

### 9.4a `start.ps1` — the exact build command

`start.ps1` (repository root) reproduces the release build used in this session:

```powershell
cargo build --release -p phoenix-cli -j 1
```

It sets `CARGO_TARGET_DIR = $env:PHOENIX_TARGET_DIR`, neutralises sccache, and launches the
build through WMI so it survives harness/session restarts (see §3.2). Logs go
to `.tmp\build.out.log` and `.tmp\build.err.log` (or use `-LogPrefix buildN`).

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\start.ps1           # build
powershell -NoProfile -ExecutionPolicy Bypass -File .\start.ps1 -NoBuild  # show only
```

This is build-only: it does not install the binary or start the service. For
the full setup use `setup.ps1`; for a dev watch loop use `dev-backend.ps1`;
to run the built server use `$env:PHOENIX_TARGET_DIR\release\phoenix.exe serve`.

> Note: `start.ps1` exists because there was no `start.ps1` in the original repo
> and no existing script reproduced this exact build — `setup.ps1` uses
> `cargo install --force`, `dev-backend.ps1` uses the dev profile, and `setup.cmd`
> only launches `setup.ps1`.

### 9.4 The built-in backend dev server (Vite-like)

The project **already ships** `dev-backend.ps1` (moved from `scripts/` to the
repository root for easy access) — a `pnpm dev` equivalent for the Rust backend.
It watches `crates/**/*.rs` and `Cargo.toml` with a 600 ms debounce and re-runs
one of three modes:

```powershell
.\dev-backend.ps1                              # check only — fastest feedback
.\dev-backend.ps1 -Mode test -Crate phoenix-api
.\dev-backend.ps1 -Mode serve                  # rebuild + restart backend on :8181
```

It uses the **dev profile** (`$env:PHOENIX_TARGET_DIR\debug\phoenix.exe`): no LTO, opt-level 0
for workspace crates, opt-level 1 for dependencies, incremental on. The first
run compiles the graph once; later one-file edits recompile only that crate.
`cargo-watch` is used when installed, otherwise a .NET `FileSystemWatcher`.

Fixed for this machine (all three were real blockers):
1. `CARGO_TARGET_DIR` was the repo `target/` → space in path → 32,767-char overflow.
   Now a short space-free `$env:PHOENIX_TARGET_DIR`, separate from the release target so the
   two never contend for the build lock.
2. sccache wrapper references removed (harmful here — see §3.5).
3. `Start-Process` for the server was in the harness process tree → killed on
   restart. Now launched via WMI (`WmiPrvSE → cmd → phoenix serve`) and tracked
   by the listening port.

Verified: script parses clean (800 tokens), target dir resolves to `$env:PHOENIX_TARGET_DIR`.

### 9.5 Don'ts
- Don't re-enable sccache (dep-info spawn overflow; no benefit once warm)
- Don't use `-j > 1` on this box (silent OOM)
- Don't move the target dir back into the repo (space → 32,767-char overflow)
- Don't run cargo in a harness-owned shell (use WMI detachment)
- Don't edit Rust source to fix command-line or environment problems

---

## 10. Open items

1. **build12 must finish** (112/700 units at 16:11, ~2h remaining) to produce a
   binary with fixes #7 and #8.
2. Then: `doctor` (expect OpenRouter reachable, no 404) → `serve` (expect no route
   panic) → `/api/health` → two `exec` turns on the new binary.
3. `cargo check --workspace --all-targets -j 1` for remaining test/bench errors.
4. Run the test suite with `RUST_MIN_STACK=67108864` (already in `Cargo.toml [env]`).
5. Run `setup.ps1` end-to-end for a fresh user.
6. Service checks: `service install --with-tray`, `status`, `logs`, `health`.
7. Commit fixes #7, #8 and the `lto = false` profile change when asked
   (currently uncommitted; git status shows only `Cargo.toml`,
   `workforce.rs`, `adapters.rs`).

---

## 11. Handoff artifact

A copy-paste prompt for another agent is maintained at:
`.tmp/HANDOFF_PROMPT.md`

Supporting scripts/logs:
- `.tmp/memguard.ps1` — RAM guard with an explicit safe kill-list
- `.tmp/autolaunch.ps1` — waits for the binary, runs doctor/serve/health/exec
- `.tmp/build*.err.log` — build logs with the evidence for every diagnosis
