===============================================================================
COPY-PASTE PROMPT FOR A NEW AI AGENT — PHOENIX CODE + BUILD OPTIMIZATION
===============================================================================
(Paste everything between the two separator lines into the new agent.)

===============================================================================

MISSION
-------
You are taking over a Phoenix AI-agent repository for a LARGE, CAREFUL
optimization task. Work ONLY inside your own git worktree. Do not touch the
main working tree. Create the worktree first, then do all edits there.

GOAL (two parts, BOTH required):
  A. CODE OPTIMIZATION: reduce duplication and increase reuse across the Rust
     workspace, WITHOUT DELETING OR DISABLING A SINGLE FEATURE. Every existing
     feature, route, tool, plugin, model and config key must keep working.
  B. BUILD/COMPILE-TIME OPTIMIZATION: make the release build and incremental
     rebuilds faster on this machine, again WITHOUT removing functionality.

This is a refactor-and-optimize task, NOT a "delete code to make it build" task.
The code already works. Prove it still works after every change.

-------------------------------------------------------------------------------
0. FIRST ACTION — CREATE YOUR WORKTREE
-------------------------------------------------------------------------------
The repository is at:
    C:\Users\PREM KUMAR\Videos\phoenix
(current branch main; the user commits frequently with terse messages.)

Create a worktree, for example:

    cd "C:\Users\PREM KUMAR\Videos\phoenix"
    git worktree add ..\phoenix-opt -b optimize/code-and-build

Then set your working directory to that new folder and confirm:
    git status --porcelain     (must be clean to start)
    git log --oneline -3

Work ONLY in the worktree from this point on. Never edit the main checkout.

-------------------------------------------------------------------------------
1. MACHINE / ENVIRONMENT CONSTRAINTS (read before changing anything)
-------------------------------------------------------------------------------
| Constraint | Value | Consequence |
|---|---|---|
| RAM | 5.9 GB total, ~1 GB free | cargo MUST use -j 1; parallel jobs are OOM-killed |
| Cores | 16 | core count is the WRONG job-count metric here |
| Checkout path | contains a space ("PREM KUMAR") | target dir must be short + space-free |
| Rust/cargo | 1.100.0, stable-x86_64-pc-windows-msvc (toolchain pinned in rust-toolchain.toml) | do not switch to nightly as default |
| Toolchain extras | rust-lld.exe linker configured; sccache REMOVED (see §4) | keep it that way |
| SurrealDB | 4.0.1 external server ALREADY RUNNING on 127.0.0.1:8000 (password in %APPDATA%\phoenix\store.pass); the embedded engine features were removed in an earlier commit | do NOT re-add embedded-db features |
| OpenRouter | API key in .env; default model `nemotron` = nvidia/nemotron-3.5-lightning:free | keep working |

HARD RULES (learned the hard way — these cost hours to discover):
  1. Use a SHORT, SPACE-FREE CARGO_TARGET_DIR (e.g. C:\phx-t). The old in-repo
     target path plus the space in "PREM KUMAR" made rustc's command line
     44,105 chars vs Windows' 32,767 limit -> "filename or extension is too
     long (os error 206)". Never move the target dir into the repo.
  2. ALWAYS `-j 1`. Two concurrent ~2 GB LLVM instances OOM-kill on 5.9 GB.
  3. sccache is DISABLED on purpose: its dep-info re-spawn overflowed the
     command line and it died under memory pressure. Do NOT re-enable it.
     (A machine-level opt-in is documented in %USERPROFILE%\.cargo\config.toml.)
  4. Launch builds DETACHED via WMI, not Start-Process:
        $cmd = 'cmd.exe /c cd /d "<worktree>" && cargo build ... > .tmp\opt.err.log 2> ...'
        Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{
            CommandLine=$cmd; CurrentDirectory="<worktree>" }
     Start-Process leaves cargo in the harness process tree; a harness restart
     killed every such build silently after 13-30 minutes with NO error in the
     log. WMI parents it to WmiPrvSE.exe so it survives.
  5. Never pipe cargo through tail/grep when the exit code matters; capture it.
  6. Do NOT change a profile key (lto, opt-level) casually: it invalidates every
     crate fingerprint and restarts a 4-5 hour build. Batch profile experiments;
     do one at a time, at the END, with a measured reason.
  7. Keep ~1 GB physical RAM free; ZCode / other apps can be killed to free
     memory, but NEVER kill opencode-cli, OpenCode or opencode-pty.exe (the
     harness). The RAM guard in .tmp/memguard.ps1 (if present in the main tree)
     uses an explicit safe kill-list.

-------------------------------------------------------------------------------
2. STATE OF THE CODE — FILES ALREADY CHANGED (committed by the user)
-------------------------------------------------------------------------------
These fixes are already in the main tree and MUST be preserved in your worktree.
Check `git log --oneline -8` and `git status --porcelain` to see the exact state.
Do not revert any of them:

  * crates/plugins/memory/phoenix-memory/src/core/service.rs
      crate::retrieval::agentic_router:: -> crate::agentic_router:: (6x).
  * crates/kernel/phoenix-plugins/src/lib.rs
      PluginStateStore added to the pub use registry::{...} re-export.
  * crates/platform/storage/phoenix-storage-surrealdb/src/repositories/unification.rs
      manual impl Debug for SurrealUnificationRepository.
  * crates/hosts/phoenix-api/src/routes/core/unification.rs
      RecipeError::Io is a tuple variant; location computed before async move.
  * crates/hosts/phoenix-cli/src/server/serve.rs
      removed an Arc<Arc<Repo>> double wrap (E0308).
  * crates/hosts/phoenix-cli/src/server/surreal_sidecar.rs
      added `use std::os::windows::process::CommandExt;` in the #[cfg(windows)] block.
  * crates/hosts/phoenix-api/src/routes/enterprise/workforce.rs
      removed duplicate .route("/api/bots/roster", get(bot_roster)) that panicked
      the server at startup.
  * crates/plugins/models/phoenix-models/src/adapters.rs
      list_models() now uses "/v1/models" instead of "/models" so OpenRouter
      discovery no longer 404s. endpoint() de-dupes bases already ending in /v1.
  * phoenix.toml (gitignored local config, but preserve the intent)
      security.workspace_roots = [".", "agent-workspace"] so the agent can read
      the repo; default_model = nemotron; [llm] enabled=false is INTENTIONAL.

Profile changes in root Cargo.toml (committed as 27c5603; preserve and extend
carefully):
  [profile.release] lto = false              (thin LTO link took 4h 9m)
  [profile.release.package.surrealdb-engine-local] opt-level = 0
  [profile.release.package.surrealdb] opt-level = 0
  [profile.release.package.phoenix-storage-surrealdb] opt-level = 0, codegen-units = 16
  [profile.release.package.phoenix-api] opt-level = 1, codegen-units = 16
  [profile.release.package.phoenix-agent-engine] opt-level = 1, codegen-units = 16
  [profile.release.package.phoenix-supervisor] opt-level = 1, codegen-units = 16
  [profile.release.package.phoenix-cli] opt-level = 1, codegen-units = 16

Helper scripts already at the repo root (preserve):
  start.ps1        - exact WMI-detached release build launcher
  dev-backend.ps1  - Vite-like dev watch loop (check/test/serve modes)
  setup.ps1        - full setup (rewritten earlier; keeps target dir short,
                     RAM-derived jobs, BOM-free .env, WMI serve launch)
  PHOENIX_BUILD_FIX_REPORT.md, BUILD_TIME_ANALYSIS.md, KIRI_RESEARCH_REPORT.md,
  SAFE_TO_REMOVE_ANALYSIS.md, CORE_PROBLEM_ANALYSIS.md,
  BUILD_SPEED_IMPROVEMENT_PLAN.md, BUILD_SPEED_ANGLES.md, STORE_RS_EXPLAINED.md
  — READ THESE. They contain all prior evidence and measurements.

-------------------------------------------------------------------------------
3. KNOWN ROOT CAUSES / WHAT IS ALREADY DONE
-------------------------------------------------------------------------------
Do NOT re-investigate these — they are diagnosed with hard evidence:
  - Command-line overflow (fixed: C:\phx-t target dir).
  - Harness process-tree kills (fixed: WMI launch).
  - OOM kills on hub crates (fixed: profile overrides + -j 1 + RAM guard).
  - 4-hour thin-LTO link (fixed: lto = false).
  - sccache dep-info overflow (fixed: wrapper removed).
  - Runtime bugs: duplicate route, OpenRouter /models 404, workspace jail
    (all fixed; verify with doctor/serve/exec after your changes).

-------------------------------------------------------------------------------
4. VERIFIED WORKING BASELINE (must still work after your work)
-------------------------------------------------------------------------------
  * phoenix doctor -> exit 0, 0 Fail (8 ok, 3 warnings).
  * phoenix serve  -> http://127.0.0.1:8181/api/health returns 200.
  * phoenix exec "<prompt>" -> completes a turn with real tool calls
    (e.g. "List the files in the current directory and tell me what this
    project is." previously returned exit 0 with fs_list_dir + 2x fs_read).
  * Frontend: bunx tsc --noEmit = 0 errors; node --test tests/unit/*.test.mjs
    = 3107 pass / 0 fail; pnpm build OK.
  * SurrealDB auth: `RETURN 1;` -> [1], exit 0.
  * UI dev server on :3000 renders the "Connect to Phoenix" screen.

This work may currently be running as a background build (build12) in the MAIN
tree. Do NOT interfere with it or share its target dir. Use your own target dir
inside your worktree (e.g. C:\phx-opt) so you never contend for the build lock.

-------------------------------------------------------------------------------
5. YOUR TASK IN DETAIL
-------------------------------------------------------------------------------
PART A — CODE OPTIMIZATION (no feature removal, ever)
  A1. Read BUILD_TIME_ANALYSIS.md, STORE_RS_EXPLAINED.md,
      CORE_PROBLEM_ANALYSIS.md, SAFE_TO_REMOVE_ANALYSIS.md first.

  A2. Highest-value target: crates/platform/storage/phoenix-storage-surrealdb/
      src/compat/store.rs — 14,384 lines, 1,523 async fns, 56 trait impls,
      167 `unavailable()` stubs, 201 MB rlib, peak 1,851-2,153 MB rustc RAM.
      Split it into per-domain modules (store_memory.rs, store_runs.rs,
      store_goals.rs, ...) with a thin re-export facade. Preserve the exact
      public API: Store, Repositories, all inherent methods, all 56 trait impls.
      A caller must not notice any change. Do this incrementally: move ONE
      domain at a time, `cargo check -p phoenix-cli -j 1` after each, commit.

  A3. Find and remove genuine code duplication ONLY where behaviour is
      identical. Use grep/AST-style comparison, not guesswork. Candidates:
        - repeated `parse_key` / `unavailable` helpers -> centralise;
        - repeated argument-forwarding blocks across the 56 trait impls;
        - duplicated constants/limits (javascript.rs has several).
      Every removal must preserve names, signatures and behaviour.

  A4. Improve reuse by extracting shared helpers into existing common crates
      (phoenix-core, phoenix-utils, phoenix-contracts) — DO NOT create a new
      crate unless measurements justify it (more crates = more link work).

  A5. Feature-gate, do NOT delete, optional subsystems (Boa/Code Mode, voice,
      computer, multimodal, graph-engine). Add Cargo features with defaults ON
      so nothing changes for existing users; make lean builds possible via
      `--no-default-features`. Propagate gates through phoenix-tools,
      phoenix-host-composition and phoenix-cli. Config `mode = "off"` must
      remain a runtime switch too.

  A6. Remove the safe small items:
        - boa_engine `fuzz` feature in root Cargo.toml:238 (verified unused).
        - if build scripts can be made to pre-generate checked-in artifacts
          (i18n data, zstd catalog) do so only with verification.
      Check phoenix-diagnostics is orphaned; leave it in members unless a
      measurement says otherwise (it helps --workspace checks).

PART B — BUILD-TIME OPTIMIZATION (measured, one change at a time)
  B1. FIRST measure, THEN change. Run in your worktree:
        cargo build --release -p phoenix-cli -j 1 --timings
      Read target/cargo-timings/cargo-timing.html. Record the top 3 crates
      and the link time in a new file BUILD_OPT_RESULTS.md.
  B2. Run a no-op build twice; if the second compiles anything, read
      CARGO_LOG=cargo::core::compiler::fingerprint=info to find always-dirty
      build scripts. Fix any bad rerun declarations.
  B3. cargo tree -d -> list duplicate crate versions. Try aligning only
      patch versions that are safe (cargo update -p X --precise Y); verify
      with full check + tests. Never force incompatible majors.
  B4. Experiment (one at a time, each with a measured before/after):
        - -Cshare-generics=y (promising: our hub crates use codegen-units=16
          and opt-level 0/1 — the exact case where it helps);
        - nightly-only -Zthreads=8 as an OPTIONAL documented path (published
          28-44% front-end gain); never make nightly the default toolchain;
        - [profile.fast] inheriting release with lto=off, opt-level=2,
          codegen-units=16, incremental=true for the dev loop (first build is
          cold; only worth it if you measure a win);
        - do NOT reintroduce sccache, mold (Linux only), -j>1, in-repo target.
  B5. Record every measurement in BUILD_OPT_RESULTS.md: cold build, warm
      build (no edits), incremental (one-line edit), link time. Keep flags,
      target and toolchain CONSTANT between measurements — changing a profile
      invalidates all 79 crates and makes comparisons meaningless.

-------------------------------------------------------------------------------
6. VERIFICATION GATES (after each meaningful change, and at the end)
-------------------------------------------------------------------------------
  [ ] cargo check -p phoenix-cli -j 1  (0 errors; warnings documented)
  [ ] cargo check --workspace --all-targets -j 1  (fix every REAL error)
  [ ] cargo build --release -p phoenix-cli -j 1 completes; binary runs
  [ ] phoenix doctor -> 0 Fail
  [ ] phoenix serve -> /api/health 200
  [ ] phoenix exec "<prompt>" -> real turn with >=1 tool call, exit 0
  [ ] frontend: bunx tsc --noEmit; node --test tests/unit/*.test.mjs
  [ ] tests: cargo test (RUST_MIN_STACK=67108864 already in Cargo.toml;
      run per-crate or batched; large links take minutes with LTO off)
  [ ] every feature still present: compare `phoenix --help`, doctor feature
      list and the API route list before/after. If a route or tool disappears,
      the change is WRONG — revert it.

-------------------------------------------------------------------------------
7. COMMIT RULES
-------------------------------------------------------------------------------
  * Commit in your worktree with clear, scoped messages (e.g.
    "refactor(storage): split store.rs facade into per-domain modules").
  * Stage ONLY files you changed. Never `git add -A` blindly.
  * Do not commit local gitignored config (.env, phoenix.toml, llm.yaml).
  * Keep commits small and revertable. One concern per commit.
  * Do not push. Do not merge into main. Report the branch name at the end.

-------------------------------------------------------------------------------
8. WHAT "DONE" MEANS
-------------------------------------------------------------------------------
  * store.rs (and any other monolith you touched) is split/reusable with an
    unchanged public API; no feature, route, tool or config key was removed.
  * Genuine duplication reduced; shared helpers extracted with tests intact.
  * Optional subsystems feature-gated with defaults ON; lean builds possible.
  * Measured build-time improvements recorded in BUILD_OPT_RESULTS.md with
    before/after numbers, and no setting was changed without a measurement.
  * All verification gates above pass in the worktree.
  * A final summary lists every file changed, every feature preserved, and
    every measured improvement (or an honest statement that a change did not
    help). Honesty is required: report null results too.

-------------------------------------------------------------------------------
9. FINAL REPORT TO THE USER
-------------------------------------------------------------------------------
Give a concise summary: worktree path, branch, commits made, files changed,
features preserved (explicitly), measured compile-time before/after, and any
remaining known issues. Do not stop at the first error; fix forward.

===============================================================================
END OF PROMPT
===============================================================================
