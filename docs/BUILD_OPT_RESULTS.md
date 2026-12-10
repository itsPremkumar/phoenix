# Build optimization results — `optimize/code-and-build` worktree

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Machine: 5.9 GB RAM / 16 cores / `-j 1` mandatory · rustc 1.100.0 stable-msvc + rust-lld · sccache off
Target dir for every measurement in this file: `$env:PHOENIX_TARGET_DIR` (cold-started fresh for baseline).
Toolchain: `stable-x86_64-pc-windows-msvc` pinned in rust-toolchain.toml. Flags constant between measurements.

---

## Deep analysis of the main-tree builds (2026-11-17, evidence from fingerprint mtimes + logs)

**Method:** cargo 1.100 stores per-crate fingerprints at `C:/phx-t/release/build/<crate>/<hash>/fingerprint/*.json`.
Their mtimes are exact per-unit completion timestamps; consecutive gaps give the real
per-crate wall times (the crate compiling *during* a gap is the one that finished next).
Analysis script: `.tmp/build_timeline.py`. Result: **932 units in a 11.65 h span** (10:09→21:48+).

### Every place the builds got lost today (chronological)
| When | What | Cost | Root cause | Status |
|---|---|---|---|---|
| build9 (~early morning) | died with E0308 + **E0599 `creation_flags` not found** (`std::os::windows::process::CommandExt` import missing in `surreal_sidecar.rs`) | full restart | Windows-only import | **fixed** (mission §2, committed) |
| build10 10:33→14:43 | **thin-LTO link: 4 h 10 m** (matches the documented 4 h 9 m) | 4 h 10 m | `lto` was still on for that build; the `lto = false` commit (27c5603) landed only afterwards | **fixed** — build12 links in minutes |
| 14:43→15:46 | **~63 min idle** between builds | ~1 h | build11 launch friction | ops lesson: keep launcher scripts queued (`.tmp/launch_*.ps1`) |
| build11 (~15:46) | died instantly: **`error: failed to parse manifest at Cargo.toml`** | restart | broken manifest during the user's quick edits | transient; current manifest parses |
| build12 16:07 | `aws-lc-sys` C/cmake build | **9.5 min** | vendored AWS-LC C compile (documented) | accepted (prebuilt-bindings feature is a risky micro-win) |
| build12 17:13→17:30 | `phoenix-storage-surrealdb` | **17.2 min** | 14,460-line facade + monomorphization, single CGU, swapping | **fixed on this branch** (split + cgu wildcard) |
| build12 18:15 | `psm` → `phoenix-provider-types` | 5.5 min | zstd-19 build-time compression of the 5.6 MB catalog | **fix queued** (A6b: check in the `.zst`) |
| build12 19:24 | `boa_engine` | **14.6 min** | JS engine at opt-level 3 with `fuzz` on | **fixed on this branch** (fuzz off; feature gate makes it skippable) |
| build12 20:44 | `phoenix-memory` | **15.1 min** | single CGU + swap | **fixed on this branch** (cgu wildcard) |
| build12 21:27 | `phoenix-agent` | **11.8 min** | 15,283-line crate, single CGU, swap | **fixed on this branch** (cgu wildcard; module split is a follow-up) |
| build12 18:30 | `phoenix-models` | **10.9 min** | single CGU + swap | **fixed on this branch** |
| build12 20:34 | `phoenix-graph-engine` | **8.2 min** | single CGU + vendored code | **fixed on this branch** |
| whole build | machine swapping throughout: **1.36 GB pagefile in use, ~0.4 GB physical free** | multiplier on every big crate | 5.9 GB RAM, `-j 1`, single-CGU LLVM instances | **fixed on this branch** (cgu 16 wildcard shrinks each LLVM instance ~16×) |

### Root-cause summary
1. **Whole-crate single-CGU LLVM instances on a 5.9 GB machine → swap stalls.** The
   `codegen-units = 1` release default made every un-overridden crate hold its entire
   IR in one LLVM instance; the box swaps; crates take 10–17 min instead of minutes.
   **Fix applied (`e2d3b3f`):** `[profile.release.package."*"] codegen-units = 16` —
   preserves every deliberate `opt-level` decision (hot-work crates stay at 3) while
   removing the memory shape that caused the stalls. Confirmed direction by
   [elijahpotter.dev (Nov 2025): 71% improvement from lowering LLVM optimization + raising codegen units](https://elijahpotter.dev/articles/improving_rust_compile_times_by_71_percent)
   and [The Rust Performance Book](https://nnethercote.github.io/perf-book/build-configuration.html).
2. **Monolithic facade recompiles** (`compat/store.rs` 14,460 lines) — fixed by the
   per-domain split on this branch (same principle as
   [Feldera's 30→2 min crate-splitting](https://www.feldera.com/blog/cutting-down-rust-compile-times-from-30-to-2-minutes-with-one-thousand-crates),
   applied to rebuild granularity rather than build parallelism, which 5.9 GB forbids).
3. **Unconditional Boa/ICU** — fixed by feature gates + vestigial dep removal + `fuzz` off.
4. **Ops losses** (4 h LTO link already fixed; idle gap; broken-manifest restart) — process, not code.

### Research verdict on remaining techniques (not applied, with reasons)
| Technique | Verdict |
|---|---|
| Cranelift codegen backend | nightly has x86_64-Windows builds, but **unwinding/exception handling is broken on Windows** (bjorn3 progress report; issue #977) — unusable for a `panic = "unwind"` workspace |
| Wild linker | **Linux-only**; Windows is roadmap-stage (Rust Foundation Innovation Lab, June 2026; macOS first) — `rust-lld` (already configured, ~20% shorter links, half the memory) stays the Windows optimum |
| `-Zthreads=8` (parallel front end) | nightly-only; **kept as a documented opt-in** (`cargo +nightly build`), never the default toolchain |
| `-Cshare-generics=y` | promising for this exact configuration (hub crates at cgu 16 + opt 0/1) — **B4 experiment**, measured before adoption |
| `[profile.fast]` dev profile | worth it only for long dev sessions (first build is another cold pass) — **B4 experiment** |
| Lower opt-level for deps (`package."*" opt-level 1`) | real additional win but changes the shipped binary's runtime profile beyond the already-accepted trade — **deferred, one-at-a-time, measured** |
| Crate splitting for parallelism (Feldera) | blocked by RAM: `-j 1` is mandatory at 5.9 GB; splitting only helps here for *rebuild* granularity (store.rs split done) |
| sccache / mold / dylib deps | already rejected with hard evidence (dep-info overflow; Linux-only; single-binary deployment) |



## Baseline (B1) — pristine tree @ f5d67de

- **Reference baseline = main-tree build12** (`C:/phx-t`, same commit family, no `--timings`):
  started 2026-11-17 ~17:30 (log first write), `cargo build --release -p phoenix-cli -j 1`.
  Wall time recorded when it finishes. Honest caveat: no per-crate Gantt for the pristine
  tree; the worktree's post-A2 `--timings` build is the measurement reference for all B
  experiments (they compare flags on one constant tree, so internal consistency holds).
- Cold build expectation from prior evidence: ~4–5 h at `-j 1` (build9: 3 h 23 m with thin LTO).

#### O1 + O2 status (applied 2026-11-17, evening)
- **O1  APPLIED** (user-approved runtime trade): third-party and
  plugin crates drop from opt 3 to 1; the explicit 0/1 entries keep precedence. Expected
  effect on the top-45 third-party units (boa 14.6, iroh 9.4, rmcp 6.0, lopdf 5.4,
  rustls 4.8, windows 4.6, rust_xlsxwriter 4.6 min...): 30-50% less LLVM time each.
  Measured at PHASE3.
- **O2 default-members ALREADY PRESENT** (cli + api): the 9 orphaned/staged crates never
  compiled in default --workspace runs; nothing to change.
- **O3 -j 2 re-test**: queued as a measured experiment AFTER PHASE3 (the -j 1 rule was
  measured pre-wildcard; per-unit LLVM instances are now ~16x smaller, so two concurrent
  rustc processes may fit - OOM strike = revert).
- **O4 close background apps during builds**: user action, frees ~1.5 GB -> fewer swaps.

## A-part state at measurement time (for honesty)
- `compat/store.rs` (14,460 lines) split into `compat/store/` (mod.rs 287 lines + 14 domain
  fragments) — method/trait/stub multisets verified identical to pristine.
- 36 identical `scoped_to` forwarders → one `macro_rules!` helper.
- `boa_engine` `fuzz` feature removed (rlib 56.7 → ~37.9 MB expected).
- code-mode/computer/multimodal feature-gated (defaults ON); graph-engine's vestigial
  `phoenix-code-mode` dep removed.


## No-op builds (B2)

- No-op 1: —
- No-op 2: —

## Duplicate versions (B3)

Full list: `.tmp/cargo_tree_dupes.txt` (2038 lines, captured 2026-11-17).
Cross-version dupes observed: darling 0.20/0.23/0.24, base64 0.22/0.23, bitflags 1/2, block-buffer 0.10/0.12, convert_case 0.10/0.11, cpufeatures 0.2/0.3, crypto-common 0.1/0.2, aho-corasick (same-version feature split), anyhow (same-version feature split), data-encoding (same-version feature split).
Safe alignments attempted: — (none yet)
Result: —

## Experiments (B4) — one change at a time, each with before/after

| # | Change | Cold/incremental | Before | After | Verdict |
|---|---|---|---|---|---|
| 1 | `-Cshare-generics=y` | — | — | — | — |
| 2 | `[profile.fast]` (opt 2, cgu 16, incremental) | — | — | — | — |
| 3 | nightly `-Zthreads=8` (optional path only) | — | — | — | documented, not adopted |

## A-part effects on compile time

(store.rs split is not expected to change a COLD full build — it changes per-domain rebuild granularity. Measured where meaningful.)
