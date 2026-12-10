# BUILD SPEED MASTER PLAN — the most advanced complete plan for this machine

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Scope:** every safe compile-time lever for the Phoenix workspace on this 5.9 GB / 16-core
Windows box, ordered by (benefit × safety ÷ cost). Everything is measured-first; nothing
here removes a feature. Companion evidence: `BUILD_OPT_RESULTS.md` (timeline + root causes).

**The three hard constraints that shape every decision:**
1. **RAM, not cores:** `-j 1` forever until RAM changes — two 2 GB LLVM instances OOM.
2. **Swap stalls are the #1 cost** — pagefile 1.36 GB in use at ~0.4 GB free; crates spend
   80% of their wall time in the page file, not LLVM.
3. **Check and build artifacts do not share** (cargo metadata vs codegen) — every
   `cargo check` is a separate graph compile; plan loops around it, don't fight it.

---

## TIER 0 — ALREADY APPLIED on `optimize/code-and-build` (16 commits, evidence in BUILD_OPT_RESULTS.md)

| # | Change | Why it works | Commit |
|---|---|---|---|
| 1 | `compat/store.rs` → 14-domain split (API verified identical) | rebuild granularity: touch one domain, recompile 1 file not 14,460 lines | 6c9c2a9…5d3086e |
| 2 | 36 `scoped_to` forwarders → 1 macro | dead codegen weight out | 1096a1a |
| 3 | code-mode/computer/multimodal **feature gates, defaults ON** + 5 dependents detached | `--no-default-features` skips Boa+ICU (~14.6 min), audio, Win32 stacks | 6f7cbef |
| 4 | graph-engine's **vestigial** `phoenix-code-mode` dep deleted (0 src refs) | Boa leaves the graph-engine subgraph entirely | 6f7cbef |
| 5 | boa `fuzz` feature removed | ~19 MB rlib + LLVM work out | e543b74 |
| 6 | **`[profile.release.package."*"] codegen-units = 16`** (wildcard, opt-levels untouched) | shrinks every whole-crate single-CGU LLVM instance ~16× → kills the swap stalls that cost 10–17 min per big crate | e2d3b3f |

## TIER A — THE DAILY LOOP (zero risk, no rebuilds triggered, use from today)

```powershell
# THE edit-verify loop (metadata only, ~5-10x faster than build; recompiles only touched crates):
cargo check -p phoenix-cli -j 1

# ALL target crates in ONE invocation (per-crate loops re-resolve features and
# recompile the whole SurrealDB graph per call — measured 3x ~1h wasted once):
cargo check -p phoenix-cli -p phoenix-api -p phoenix-arch-tests -j 1

# Fix-loop accelerator: continue past errors, collect EVERYTHING in one pass
# (fewer fix/recheck cycles — each cycle costs minutes here):
cargo check -p phoenix-cli -j 1 --keep-going

# Auto-fix the mechanical errors before reading them:
cargo fix --workspace --allow-dirty --allow-staged -j 1

# Lint pass (once per milestone, not per edit):
cargo clippy -p phoenix-cli -j 1 -- -W clippy::all

# Warm-build proof (should compile NOTHING; if not, fingerprint debugging):
cargo check -p phoenix-cli -j 1
CARGO_LOG=cargo::core::compiler::fingerprint=info cargo check -p phoenix-cli -j 1

# Where the time actually goes (Gantt; open target/cargo-timings/cargo-timing.html):
cargo build --release -p phoenix-cli -j 1 --timings

# Which generic functions generate the most LLVM IR (monomorphization hogs):
cargo install cargo-llvm-lines
cargo llvm-lines --release -p phoenix-cli | head -30

# Per-crate build-time profile:
cargo install cargo-bloat
cargo bloat --time --release -p phoenix-cli

# Find MORE vestigial dependencies (found graph-engine's unused code-mode this way):
cargo install cargo-machete
cargo machete

# Find which crate forces a specific dependency version:
cargo tree -i <crate>

# Duplicate versions (full list already in .tmp/cargo_tree_dupes.txt):
cargo tree -d

# Dependency update with safe alignment only:
cargo update -p <crate> --precise <version>

# Tests: RUST_MIN_STACK=67108864 is already set in repo config; batch crates
# into ONE cargo test invocation to share feature resolution.
```

**Dev-loop scripts already in the repo:** `dev-backend.ps1 -Mode check|test|serve` wraps this.

## TIER B — MEASURED EXPERIMENTS (one at a time; protocol in §6)

| # | Experiment | Expected | Risk | Protocol |
|---|---|---|---|---|
| E1 | **`RUSTFLAGS="-C share-generics=y"`** | dedupes monomorphized generics across CGUs — our hub crates (cgu 16, opt 0/1) are the textbook case; biggest remaining single lever | fingerprints invalidated (one cold build); small runtime size cost; verify binary still runs | measure cold build + one-crate incremental before/after on C:/phx-opt |
| E2 | **`[profile.fast]`**: inherits release, `lto=false`, `opt-level=2`, `codegen-units=16`, `incremental=true` | incremental release-grade dev loop: 12–15 min → seconds for one-line fixes (published case); first `fast` build is a cold pass in a SEPARATE target dir | disk cost (~another large target); nothing ships from `fast` | only if long dev sessions are expected |
| E3 | **Re-enable `incremental` for dev** — repo `.cargo/config.toml` currently sets `[profile.dev] incremental = false` (artifact-size choice) — flip to true (or scope to `[profile.dev.package.phoenix-*]`-style via package overrides where supported) | every dev/test rebuild reuses local codegen state → faster edit-test loop | larger target dir | measure a one-line-edit `cargo test -p phoenix-tools` before/after |
| E4 | **`link.exe /INCREMENTAL` for the dev profile only** (`[profile.dev] rustflags`/linker override to MSVC link.exe; keep rust-lld for release) | rust-lld has NO incremental linking; link.exe's /INCREMENTAL makes re-links after small edits near-instant (lld wins per-link, incremental wins per-re-link) | linker switch must not touch release; verify dev binaries run | honest A/B: dev-profile re-link time after a one-line change |
| E5 | **`cargo-hakari`** ([crates.io](https://crates.io/crates/cargo-hakari), up to 2× on large workspaces): generates a `workspace-hack` crate unifying dependency feature-sets across all 79 members | prevents recompiling shared deps per feature-set permutation across check/test/different-package builds | adds a synthetic crate + dep lines; `cargo hakari verify` must stay green in CI-style checks | run `cargo hakari plan` first, review, then measure |
| E6 | **`[profile.release.package."*"] opt-level = 1`** (on top of the cgu-16 wildcard) | cuts LLVM optimization time on every remaining crate (the [71%-improvement lever](https://elijahpotter.dev/articles/improving_rust_compile_times_by_71_percent)); agent runtime is model-I/O bound so the cost is small — BUT this is the biggest runtime trade on this list | shipped binary gets slower; deliberate opt-3 decisions get overridden | decide explicitly with the user; measure cold build + a real `phoenix exec` turn |
| E7 | **`cargo nextest`** with `-j 2` for TEST execution (build stays `-j 1`) | parallel test run (tests are small-RAM; 2 jobs is safe) | each test binary links big (~900 MB for storage-adjacent crates) — build time unchanged, RUN time parallel | measure suite wall time |
| E8 | **A6b precompressed catalog**: check in `canonical_models.json.zst`, build.rs copies when newer than the JSON, else compresses (byte-verified) | removes the 5.5-min provider-types build-script stall from every cold build | none (byte-equality asserted) | implement after first build artifact exists |
| E9 | **aws-lc-sys `prebuilt` bindings feature** | skips bindgen/cmake binding generation (~part of the 9.5-min stall) | platform binding mismatch risk on a crypto crate — verify all TLS tests | experiment only if E8 leaves cold builds long |

## TIER C — MACHINE-LEVEL (user actions; the agent cannot do these)

| # | Action | Why |
|---|---|---|
| C1 | **Antivirus/Defender exclusions** for `$env:PHOENIX_TARGET_DIR`, `$env:PHOENIX_TARGET_DIR`, `<user-home>\.cargo`, both worktree paths, and `%USERPROFILE%\.rustup` | real-time scanning of thousands of rlib/rmeta writes is a classic hidden 10–30% Windows build tax. This box runs third-party security software (the AV blocked the VS installer before) — check ITS console for exclusions; `Get-MpPreference` is provider-blocked here |
| C2 | **Static pagefile sizing** (e.g. fixed 16 GB on the fastest drive) | currently 12.6 GB allocated / 1.36 GB in use and growing — a fixed pagefile avoids dynamic-resize stalls mid-compile |
| C3 | **RAM upgrade to 16+ GB** | THE fundamental fix: unlocks `-j 2/4` (16 cores are idle), removes swap entirely, makes `-Zthreads` parallel frontend safe. Everything else is a mitigation until this lands |
| C4 | Put `CARGO_TARGET_DIR` on the fastest SSD (already `$env:PHOENIX_TARGET_DIR` / `$env:PHOENIX_TARGET_DIR`) | verify both are NVMe-grade, not HDD |

## TIER D — FREE FUTURE WINS (already announced upstream; just keep the toolchain current)

| When | What | Effect here |
|---|---|---|
| **Nightly since Nov 16, 2026 — default ON** | [Parallel frontend](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly) (2 threads nightly-default; ~22–44% check gains; [2026 project goal](https://goals.rust-lang.org/2026/parallel-front-end.html)) | stabilizes "likely late-1.10x" → Phoenix gets it for FREE on stable; until then nightly opt-in only |
| **Rust 1.101.0 (Dec 24, 2026)** | [next-generation trait solver stabilization](https://blog.rust-lang.org/2026/11/16/enabling-parallel-frontend-on-nightly) | faster type-checking across the 1M-line graph |
| In progress | **Cargo shared artifacts between `cargo check` and `cargo build`** | would end the double-compile penalty that dominates this machine's loops |
| Roadmap | Wild linker Windows/PE-COFF port ([Linux-only today](https://rustfoundation.org/media/welcoming-wild-to-the-rust-innovation-lab)) | potential link-time drop beyond rust-lld |

## §6 EXPERIMENT PROTOCOL (non-negotiable)

1. One variable per measurement; keep target dir, toolchain, flags constant.
2. Measure: **cold build → warm no-op → one-line incremental → link time** (the 4-metric harness).
3. Adopt only on a measured win; revert otherwise and record the null result honestly.
4. Profile keys are batched, never casual — each change invalidates all fingerprints.
5. WMI-detached launches only; never pipe cargo through `tail/grep` (exit-code trap); explicit `EXIT=$?`.

## §7 HARD REJECTIONS (evidence-backed, do not revisit)

| Rejected | Why |
|---|---|
| sccache | dep-info re-spawn overflows Windows 32,767-char cmdline (os error 206); cache ≈ worthless once fingerprints warm |
| mold / mold 3.0 | [mold 3.0 (Oct 2026, Rust rewrite)](https://www.phoronix.com/news/Mold-Linker-In-Rust-Coming) still has **no Windows PE support** ([issue #190](https://github.com/rui314/mold/issues/190)) |
| cranelift backend | x86_64-Windows nightly builds exist but **unwinding/exceptions broken** — unusable for `panic = "unwind"` |
| Wild linker today | Linux-only; PE/COFF is roadmap-stage |
| `-j > 1` | OOM kills at 5.9 GB (repeatedly reproduced) |
| Dynamic-library deps | breaks single-binary deployment |
| Lighter dep swaps (ureq/lexopt/miniserde) | reqwest/clap/serde wired into hundreds of files — churn >> win |
