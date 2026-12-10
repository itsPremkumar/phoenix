# Build / compile speed improvement plan

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Date:** 2026-11-17
**Sources:** Cargo Book (build performance, profiles), Rust Blog "Enabling the
parallel frontend on nightly" (2026-11-16), InfoWorld, corrode.dev, VegaLoop CI
case study, gpoblon.net measured guide, waleson.com CI case study, plus everything
measured empirically in this session (builds 6–12).

---

## 0. Where we are now

- Environment: **5.9 GB RAM, 16 cores**, Windows MSVC, checkout path has a space.
- `cargo build --release -p phoenix-cli -j 1` takes **~4–5 h cold**, ~15 min for a
  one-crate fix now that LTO is off.
- Root causes already fixed: space in path (44,105-char command line), sccache
  dep-info overflow, OOM kills, harness process-tree reaping, 4-hour thin-LTO link.

---

## 1. Techniques ranked by (benefit × safety) for THIS machine

### ✅ TIER 1 — already applied (do not redo)

| Technique | Why it helped | Evidence |
|---|---|---|
| Short space-free `CARGO_TARGET_DIR = $env:PHOENIX_TARGET_DIR` | removed quoting that doubled path lengths | `phoenix-subagents` 44,105 chars → compiles |
| No sccache wrapper | its dep-info re-spawn overflowed cmdline and died under memory pressure | `os error 206`, "server shut down" warnings |
| `-j 1` | 5.9 GB cannot host two 2 GB LLVM instances | repeated silent OOM kills at -j>1 |
| WMI-detached launch | harness killed process trees at 13–30 min | build9+ ran 5 h without dying |
| `[profile.release] lto = false` | thin LTO link took 4h 9m (459 objects) | build10 timing |
| 5 per-package `opt-level = 1/0` + `codegen-units = 16` | kept hub crates under 2 GB | storage 2,153 → 1,851 MB |
| `dev-backend.ps1` dev profile for iteration | no LTO, incremental on, only touched crate rebuilds | script fixed this session |

### ✅ TIER 2 — safe to apply now (small/low-risk wins)

| # | Technique | Effect | Risk |
|---|---|---|---|
| 1 | Remove `"fuzz"` from `boa_engine` (`Cargo.toml:238`) | 56.7 → 37.9 MB rlib; no code uses it | low — needs one compile to confirm |
| 2 | Check in generated i18n data and the zstd-19 catalog instead of build.rs work | removes build-script work on every clean build | low — build.rs already caches via rerun flags |
| 3 | `debug = false` in release (already default) / `strip = "symbols"` (already set) | nothing to do | — |
| 4 | Use `cargo check -p phoenix-cli` (or `dev-backend.ps1 -Mode check`) for the edit loop | 5–10× faster than build; no codegen | none |

### ⚠️ TIER 3 — real wins, need setup/nightly or source changes

| # | Technique | Published benefit | Applies here? |
|---|---|---|---|
| 5 | **Parallel front end** `-Zthreads=8` | Rust Blog 2026-11-16: check ~44% faster, debug ~36% faster, opt ~28% faster with 8 threads; full builds ~25% in a CI case study. Incremental only 3–5% | **needs nightly**; this workspace is pinned to `stable`. Could add a nightly-only opt-in config without disturbing stable builds |
| 6 | **Cranelift codegen backend** | 10–15% faster codegen (rustc benchmarks); Zed: 5% with debuginfo off, 12% line-tables-only; waleson.com dropped it after a year because LLVM caught up | needs nightly + Windows support caveat; runtime ~8–25% slower; good for edit-compile-test only |
| 7 | **Fast linker (wild/mold/lld)** | waleson.com: linker saves 12–15 s per rebuild; mold 4.9× faster than lld on Linux | **Windows**: mold is Linux-only; `rust-lld.exe` already configured here ("~20% shorter links, half the memory"). Nothing better available on Windows |
| 8 | `[profile.fast]` inheriting release, `lto=off`, `opt-level=2`, `codegen-units=16`, `incremental=true` | cited case: 12–15 min → 13 s per edit (~60×) | first `fast` build is another cold ~2–4 h in a separate target dir; worth it only for a long dev session |
| 9 | Feature-gate Code Mode / voice / computer / graph-engine | would skip Boa+ICU (37.9 MB + icu crates), audio, Win32 automation | medium refactor across 4 crates; not while build12 runs |
| 10 | Split `compat/store.rs` (1,523 async fns) into per-domain modules | biggest long-term win: touch one repository, recompile 1 file not 14k lines | real refactor, needs full validation |
| 11 | `cargo-bloat --time` / `-Ztime-passes` / `-Zmacro-stats` | measures per-crate time, LLVM time, macro expansion | nightly for the -Z flags; useful before any refactor |
| 12 | Lighter crate swaps (`reqwest`→`ureq`, `clap`→`lexopt`, `serde`→`miniserde`) | corrode.dev: 2:22 → 26 s in one case | **not realistic here**: reqwest/clap/serde are wired into hundreds of files (1,841 surrealdb uses alone) |
| 13 | `cargo add-dynamic` (wrap deps as dylibs) | InfoWorld: dramatically faster linking | not native to Rust; conflicts with single-binary deployment |

### ❌ TIER 4 — explicitly not applicable

| Technique | Why not |
|---|---|
| sccache shared cache | already removed: dep-info overflow on this workspace, and single-machine use has little benefit (InfoWorld: "negligible" solo; needs shared team backend) |
| `-j` > 1 | 5.9 GB → OOM kills |
| Target dir inside repo | space in path → 32,767-char overflow |
| `-Zthreads` on stable | unstable; pinned toolchain is `stable-x86_64-pc-windows-msvc` |
| mold | Linux only |
| More RAM (increases `jobs`) | physical hardware constraint; can't change from software |

---

## 2. Concrete plan (ordered)

### Now — finish build12
No source/config changes. Any edit restarts a 4h build.

### After build12 lands and the stack is verified
1. Apply Tier-2 #1 (remove `fuzz` from boa) → rebuild → confirm `doctor`/`exec`.
2. Set up `dev-backend.ps1` as the default iteration loop (already fixed).
3. If a long session with many fixes is expected: add `[profile.fast]` and build
   once into a separate target dir; use it for all edits, keep `--release` for ship.

### Optional experiment (only if you want to pursue nightly)
4. Install `nightly` toolchain and try:
   ```
   CARGO_TARGET_DIR=C:\phx-nightly cargo +nightly build --release -p phoenix-cli -j 1 -Zthreads=8
   ```
   Measure. If it works and helps, make it a documented opt-in; do not change the
   pinned stable toolchain. (Published: ~28–44% faster front end.)

### Medium refactors (separate task, after everything is stable)
5. Feature-gate Code Mode / voice / computer.
6. Split `store.rs` and the API router.
7. Pre-generate i18n and catalog artifacts.

---

## 3. Measurement advice (from the research)
- Use `cargo build --timings` → `target/cargo-timings/cargo-timing.html` to see the
  real critical path before refactoring (we already did the equivalent manually).
- Use `cargo bloat --time` for per-crate build time.
- Keep toolchain, flags and features constant when comparing — otherwise you're
  measuring different graphs (we learned this with profile changes invalidating
  all fingerprints).
- For incremental: `incremental = true` helps workspace crates only; sccache and
  incremental conflict (one of the reasons sccache was a poor fit here).

---

## 4. Honest bottom line

The big wins are **already in place** (path, sccache, jobs, LTO, profiles, detachment).
The remaining cold-build time is dominated by monomorphization in a 1M-line graph —
a hardware/refactor problem, not a flag problem. The cheapest *additional* wins:
- remove boa's `fuzz` feature (Tier 2),
- use the dev watch loop instead of release builds for iteration,
- optionally try `-Zthreads=8` on nightly (published 28–44% front-end gain).
